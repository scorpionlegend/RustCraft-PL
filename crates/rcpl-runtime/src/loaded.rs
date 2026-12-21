use crate::{descriptor::NativePlugin, error::Error, host::HostRuntime, state::FailureStage};
use rcpl_abi::{
    status, HostApi, PluginDestroyFn, PluginHandlePtr, PluginStartFn, PluginStopFn, RcplError,
};
use rcpl_loader::DynamicLibrary;
use rcpl_metadata::PluginMetadata;
use std::ffi::CString;
use std::mem;
use std::sync::Arc;

/// A plugin instance created through the ABI.
///
/// Calls are serialized by the manager. The native library is unloaded only
/// after the instance has been destroyed, or intentionally leaked when a stop
/// failure means plugin code may still be running.
pub(crate) struct LoadedPlugin {
    metadata: PluginMetadata,
    library: Option<DynamicLibrary>,
    handle: PluginHandlePtr,
    start: PluginStartFn,
    stop: PluginStopFn,
    destroy: PluginDestroyFn,
    /// Boxed so its address remains stable: the plugin receives a pointer to
    /// this table during create and may retain it until destroy.
    _host_api: Option<Box<HostApi>>,
    host_runtime: Option<Arc<HostRuntime>>,
    instance_state: InstanceState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InstanceState {
    Created,
    Started,
    StartFailed,
    Stopped,
    StopFailed,
    Destroyed,
}

impl LoadedPlugin {
    pub(crate) fn load(
        native: NativePlugin,
        host_runtime: Arc<HostRuntime>,
        host_api: HostApi,
    ) -> Result<Self, Error> {
        let NativePlugin {
            library,
            metadata,
            metadata_sources: _,
            extensions: _,
            abi_version: _,
            create,
            start,
            stop,
            destroy,
        } = native;
        let id = metadata.id.clone();
        let mut handle: PluginHandlePtr = std::ptr::null_mut();
        let mut error = RcplError::new(status::INTERNAL);
        // Heap allocation keeps the table's address stable after this
        // function returns. The plugin may retain the pointer until destroy.
        let host_api = Box::new(host_api);
        // SAFETY: the host API is valid for the plugin lifetime and the out
        // pointers are valid stack values.
        let result = unsafe { create(host_api.as_ref(), &mut handle, &mut error) };
        if result != status::OK {
            if !handle.is_null() {
                // Defensive cleanup for a plugin that returned an error but
                // also produced a handle.
                // SAFETY: the handle came from this plugin's create function.
                unsafe { destroy(handle) };
            }
            return Err(Error::plugin_call(
                id,
                FailureStage::Initialization,
                result,
                &error,
            ));
        }
        if handle.is_null() {
            return Err(Error::PluginCall {
                id,
                stage: FailureStage::Initialization,
                code: status::INTERNAL,
                message: "create returned success with a null plugin handle".into(),
            });
        }
        Ok(Self {
            metadata,
            library: Some(library),
            handle,
            start,
            stop,
            destroy,
            _host_api: Some(host_api),
            host_runtime: Some(host_runtime),
            instance_state: InstanceState::Created,
        })
    }

    pub(crate) fn is_active(&self) -> bool {
        self.instance_state == InstanceState::Started
    }

    /// Resolves a host-defined symbol from this plugin library.
    ///
    /// The caller ties the returned address to a manager borrow so the
    /// library cannot be unloaded while it is used.
    pub(crate) fn resolve_symbol(&self, name: &str) -> Result<*mut std::ffi::c_void, Error> {
        let symbol = CString::new(name).map_err(|_| Error::InvalidSymbolName {
            name: name.to_owned(),
        })?;
        let library = self.library.as_ref().ok_or_else(|| Error::Unsupported {
            message: "plugin library is no longer loaded".into(),
        })?;
        // SAFETY: the manager guard holds the library loaded for the lifetime
        // of the returned symbol.
        unsafe { library.resolve(&symbol) }.map_err(Error::Loader)
    }

    pub(crate) fn start(&mut self) -> Result<(), Error> {
        match self.instance_state {
            InstanceState::Started => return Ok(()),
            InstanceState::Created => {}
            InstanceState::StartFailed => {
                return Err(self.invalid_call(
                    FailureStage::Start,
                    "start cannot be retried after a failed start",
                ));
            }
            InstanceState::Stopped => {
                return Err(self.invalid_call(
                    FailureStage::Start,
                    "a stopped plugin must be unloaded; it cannot be restarted",
                ));
            }
            InstanceState::StopFailed => {
                return Err(self.invalid_call(FailureStage::Start, "plugin stop previously failed"));
            }
            InstanceState::Destroyed => {
                return Err(self.invalid_call(FailureStage::Start, "plugin was destroyed"));
            }
        }
        let mut error = RcplError::new(status::INTERNAL);
        // SAFETY: the handle is live and owned by this instance.
        let result = unsafe { (self.start)(self.handle, &mut error) };
        if result == status::OK {
            self.instance_state = InstanceState::Started;
            Ok(())
        } else {
            self.instance_state = InstanceState::StartFailed;
            Err(Error::plugin_call(
                self.metadata.id.clone(),
                FailureStage::Start,
                result,
                &error,
            ))
        }
    }

    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        match self.instance_state {
            InstanceState::Started => {}
            InstanceState::Created | InstanceState::StartFailed | InstanceState::Stopped => {
                return Ok(());
            }
            InstanceState::StopFailed => {
                return Err(self.invalid_call(
                    FailureStage::Stop,
                    "stop previously failed; the plugin may still be executing",
                ));
            }
            InstanceState::Destroyed => {
                return Err(self.invalid_call(FailureStage::Stop, "plugin was destroyed"));
            }
        }
        let mut error = RcplError::new(status::INTERNAL);
        // SAFETY: the handle is live and owned by this instance.
        let result = unsafe { (self.stop)(self.handle, &mut error) };
        if result == status::OK {
            self.instance_state = InstanceState::Stopped;
            Ok(())
        } else {
            self.instance_state = InstanceState::StopFailed;
            Err(Error::plugin_call(
                self.metadata.id.clone(),
                FailureStage::Stop,
                result,
                &error,
            ))
        }
    }

    /// Stops if needed, destroys the instance, and leaves the library loaded.
    ///
    /// The caller drops this value after this succeeds to unload the library.
    pub(crate) fn prepare_unload(&mut self) -> Result<(), Error> {
        if self.instance_state == InstanceState::Started {
            self.stop()?;
        }
        if self.instance_state == InstanceState::StopFailed {
            return Err(self.invalid_call(
                FailureStage::Unload,
                "refusing to unload after a failed stop",
            ));
        }
        if !self.handle.is_null() {
            // SAFETY: the instance is not started and the handle is live.
            unsafe { (self.destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
        self.instance_state = InstanceState::Destroyed;
        Ok(())
    }

    /// Intentionally abandons the instance without calling any plugin code or
    /// unloading the library.
    ///
    /// Used only when the manager is being dropped after a shutdown failure:
    /// another plugin may still depend on this one, so unloading in an
    /// unknown order would be unsafe. The library, host context, and host API
    /// table are leaked for the remaining lifetime of the process.
    pub(crate) fn leak(mut self) {
        if let Some(library) = self.library.take() {
            mem::forget(library);
        }
        if let Some(host) = self.host_runtime.take() {
            mem::forget(host);
        }
        if let Some(host_api) = self._host_api.take() {
            mem::forget(host_api);
        }
        self.handle = std::ptr::null_mut();
        self.instance_state = InstanceState::Destroyed;
    }

    fn invalid_call(&self, stage: FailureStage, message: &str) -> Error {
        Error::PluginCall {
            id: self.metadata.id.clone(),
            stage,
            code: status::INVALID_STATE,
            message: message.to_owned(),
        }
    }
}

impl Drop for LoadedPlugin {
    fn drop(&mut self) {
        if self.instance_state == InstanceState::Destroyed {
            return;
        }
        if self.instance_state == InstanceState::Started {
            let mut error = RcplError::new(status::INTERNAL);
            // SAFETY: the handle is live. The plugin must not unwind.
            let result = unsafe { (self.stop)(self.handle, &mut error) };
            if result == status::OK {
                self.instance_state = InstanceState::Stopped;
            } else {
                self.instance_state = InstanceState::StopFailed;
            }
        }
        if self.instance_state == InstanceState::StopFailed {
            // The plugin may still have code executing. Unloading would
            // invalidate its code and the host context, so intentionally leak
            // both. The process remains sound at the cost of resources.
            if let Some(library) = self.library.take() {
                mem::forget(library);
            }
            if let Some(host) = self.host_runtime.take() {
                mem::forget(host);
            }
            if let Some(host_api) = self._host_api.take() {
                mem::forget(host_api);
            }
            return;
        }
        if !self.handle.is_null() {
            // SAFETY: the instance is not started and the handle is live.
            unsafe { (self.destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
        self.instance_state = InstanceState::Destroyed;
    }
}

impl std::fmt::Debug for LoadedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadedPlugin")
            .field("id", &self.metadata.id)
            .field("version", &self.metadata.version)
            .field("instance_state", &self.instance_state)
            .finish()
    }
}
