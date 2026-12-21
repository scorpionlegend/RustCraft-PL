use crate::error::Error;
use rcpl_abi::{
    check_abi_compatibility, AbiVersion, PluginCreateFn, PluginDescriptor, PluginDescriptorFn,
    PluginDestroyFn, PluginStartFn, PluginStopFn, RcplStr, ABI_VERSION, PLUGIN_DESCRIPTOR_MAGIC,
    PLUGIN_DESCRIPTOR_SYMBOL,
};
use rcpl_loader::DynamicLibrary;
use rcpl_metadata::{
    parse_version, parse_version_requirement, DependencySpec, MetadataError, MetadataExtensions,
    MetadataRequirements, MetadataResolver, PluginId, PluginMetadata,
};
use std::ffi::{c_void, CStr};
use std::mem;
use std::path::Path;

/// A very generous bound used to reject nonsensical descriptor sizes before
/// trusting the rest of the structure.
const MAX_DESCRIPTOR_SIZE: usize = 1024 * 1024;

/// Prefix of the v1 descriptor read before trusting `struct_size`.
#[repr(C)]
#[derive(Clone, Copy)]
struct DescriptorHeader {
    magic: u64,
    struct_size: usize,
    abi_version: AbiVersion,
}

/// A native library with a validated RCPL descriptor.
pub(crate) struct NativePlugin {
    pub(crate) library: DynamicLibrary,
    pub(crate) metadata: PluginMetadata,
    pub(crate) metadata_sources: Vec<String>,
    pub(crate) extensions: MetadataExtensions,
    pub(crate) abi_version: AbiVersion,
    pub(crate) create: PluginCreateFn,
    pub(crate) start: PluginStartFn,
    pub(crate) stop: PluginStopFn,
    pub(crate) destroy: PluginDestroyFn,
}

impl NativePlugin {
    /// Opens and validates a plugin library. All descriptor strings are copied
    /// into owned metadata before this returns.
    pub(crate) fn open(
        path: &Path,
        requirements: &MetadataRequirements,
        metadata_resolver: &MetadataResolver,
    ) -> Result<Self, Error> {
        let library = DynamicLibrary::open(path)?;
        let symbol = CStr::from_bytes_with_nul(PLUGIN_DESCRIPTOR_SYMBOL)
            .expect("RCPL descriptor symbol is NUL-terminated");
        // SAFETY: the symbol name is valid; interpreting the symbol is checked
        // by the function-pointer size test below.
        let raw = unsafe { library.resolve(symbol) }?;
        if mem::size_of::<PluginDescriptorFn>() != mem::size_of::<*mut c_void>() {
            return Err(Error::Unsupported {
                message: "platform function pointers and data pointers have different sizes".into(),
            });
        }
        // SAFETY: the exported symbol is defined by the RCPL ABI as a
        // descriptor getter, and the platform size check above passed.
        let descriptor_fn: PluginDescriptorFn = unsafe { mem::transmute_copy(&raw) };
        // SAFETY: calling the plugin's exported getter is the ABI contract.
        // A plugin that panics here violates the ABI; a panic cannot be made
        // safe by the host.
        let descriptor = unsafe { descriptor_fn() };
        // SAFETY: the pointer is validated before fields beyond the header are
        // read. Native code remains trusted code.
        let validated = unsafe {
            validate_descriptor(
                descriptor,
                ABI_VERSION,
                requirements,
                metadata_resolver,
                library.path(),
            )?
        };
        Ok(Self {
            library,
            metadata: validated.metadata,
            metadata_sources: validated.metadata_sources,
            extensions: validated.extensions,
            abi_version: validated.abi_version,
            create: validated.create,
            start: validated.start,
            stop: validated.stop,
            destroy: validated.destroy,
        })
    }

    pub(crate) fn path(&self) -> &Path {
        self.library.path()
    }
}

#[derive(Debug)]
struct ValidatedDescriptor {
    abi_version: AbiVersion,
    metadata: PluginMetadata,
    metadata_sources: Vec<String>,
    extensions: MetadataExtensions,
    create: PluginCreateFn,
    start: PluginStartFn,
    stop: PluginStopFn,
    destroy: PluginDestroyFn,
}

/// Validates a raw descriptor and copies everything the host retains.
///
/// # Safety
///
/// `pointer` must be null or point to a readable RCPL descriptor whose borrowed
/// strings and lists remain valid for this call. The host cannot prove these
/// properties for native code.
unsafe fn validate_descriptor(
    pointer: *const PluginDescriptor,
    host_abi: AbiVersion,
    requirements: &MetadataRequirements,
    metadata_resolver: &MetadataResolver,
    path: &Path,
) -> Result<ValidatedDescriptor, Error> {
    if pointer.is_null() {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "descriptor pointer is null".into(),
        });
    }
    if (pointer as usize) % mem::align_of::<PluginDescriptor>() != 0 {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "descriptor pointer is misaligned".into(),
        });
    }

    // SAFETY: non-null and aligned; reading the fixed prefix does not depend on
    // the descriptor's self-reported size. Native code remains trusted.
    let header = unsafe { pointer.cast::<DescriptorHeader>().read() };
    if header.magic != PLUGIN_DESCRIPTOR_MAGIC {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!(
                "descriptor magic is {:#x}, expected {:#x}",
                header.magic, PLUGIN_DESCRIPTOR_MAGIC
            ),
        });
    }
    if header.struct_size < mem::size_of::<PluginDescriptor>() {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!(
                "descriptor is {} bytes, at least {} are required",
                header.struct_size,
                mem::size_of::<PluginDescriptor>()
            ),
        });
    }
    if header.struct_size > MAX_DESCRIPTOR_SIZE {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!("descriptor size {} is implausible", header.struct_size),
        });
    }
    let compatibility = check_abi_compatibility(header.abi_version, host_abi);
    if !compatibility.is_compatible() {
        return Err(Error::AbiIncompatible {
            path: path.to_path_buf(),
            plugin: header.abi_version,
            host: host_abi,
            detail: compatibility,
        });
    }

    // SAFETY: the header declared at least the v1 size, magic and ABI matched,
    // and alignment was checked. As always with native plugins, the memory
    // guarantee ultimately rests on trusted producer code.
    let descriptor = unsafe { &*pointer };
    if descriptor.abi_version != header.abi_version {
        return Err(Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: "descriptor ABI version changed between header and body".into(),
        });
    }

    let id = PluginId::new(read_string(descriptor.id, "id", path)?).map_err(|source| {
        Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(source),
        }
    })?;
    let name = read_string(descriptor.name, "name", path)?;
    let version =
        parse_version(&read_string(descriptor.version, "version", path)?).map_err(|source| {
            Error::InvalidMetadata {
                path: path.to_path_buf(),
                source: Box::new(source),
            }
        })?;
    let description = read_string(descriptor.description, "description", path)?;
    let license = non_empty(read_string(descriptor.license, "license", path)?);
    let homepage = non_empty(read_string(descriptor.homepage, "homepage", path)?);

    let mut metadata = PluginMetadata::new(id, name, version);
    metadata.description = description;
    metadata.license = license;
    metadata.homepage = homepage;

    // SAFETY: descriptor list contract is upheld by the native producer.
    let authors =
        unsafe { descriptor.authors.as_slice() }.map_err(|error| Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!("invalid authors list: {error}"),
        })?;
    if authors.len() > requirements.max_authors {
        return Err(Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(MetadataError::TooManyAuthors {
                count: authors.len(),
                max: requirements.max_authors,
            }),
        });
    }
    for author in authors {
        metadata
            .authors
            .push(read_string(*author, "authors", path)?);
    }

    // SAFETY: same as authors.
    let capabilities = unsafe { descriptor.capabilities.as_slice() }.map_err(|error| {
        Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!("invalid capabilities list: {error}"),
        }
    })?;
    if capabilities.len() > requirements.max_capabilities {
        return Err(Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(MetadataError::TooManyCapabilities {
                count: capabilities.len(),
                max: requirements.max_capabilities,
            }),
        });
    }
    for capability in capabilities {
        metadata
            .capabilities
            .insert(read_string(*capability, "capabilities", path)?);
    }

    // SAFETY: same as authors.
    let dependencies = unsafe { descriptor.dependencies.as_slice() }.map_err(|error| {
        Error::InvalidDescriptor {
            path: path.to_path_buf(),
            reason: format!("invalid dependency list: {error}"),
        }
    })?;
    if dependencies.len() > requirements.max_dependencies {
        return Err(Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(MetadataError::TooManyDependencies {
                count: dependencies.len(),
                max: requirements.max_dependencies,
            }),
        });
    }
    for dependency in dependencies {
        let unknown_flags = dependency.flags & !rcpl_abi::dependency_flags::KNOWN;
        if unknown_flags != 0 {
            return Err(Error::InvalidDescriptor {
                path: path.to_path_buf(),
                reason: format!("dependency uses unknown flags {unknown_flags:#x}"),
            });
        }
        let dependency_id = PluginId::new(read_string(dependency.id, "dependency id", path)?)
            .map_err(|source| Error::InvalidMetadata {
                path: path.to_path_buf(),
                source: Box::new(source),
            })?;
        let requirement = parse_version_requirement(&read_string(
            dependency.version_requirement,
            "dependency version requirement",
            path,
        )?)
        .map_err(|source| Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
        metadata.dependencies.push(DependencySpec::new(
            dependency_id,
            requirement,
            dependency.is_optional(),
        ));
    }

    let resolved = metadata_resolver
        .resolve(path, &metadata)
        .map_err(|source| Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;
    let metadata = resolved.metadata;
    let metadata_sources = resolved.applied_sources;
    let extensions = resolved.extensions;

    requirements
        .validate(&metadata)
        .map_err(|source| Error::InvalidMetadata {
            path: path.to_path_buf(),
            source: Box::new(source),
        })?;

    let create = descriptor.create.ok_or_else(|| Error::MissingEntryPoint {
        path: path.to_path_buf(),
        entry: "create",
    })?;
    let start = descriptor.start.ok_or_else(|| Error::MissingEntryPoint {
        path: path.to_path_buf(),
        entry: "start",
    })?;
    let stop = descriptor.stop.ok_or_else(|| Error::MissingEntryPoint {
        path: path.to_path_buf(),
        entry: "stop",
    })?;
    let destroy = descriptor.destroy.ok_or_else(|| Error::MissingEntryPoint {
        path: path.to_path_buf(),
        entry: "destroy",
    })?;

    Ok(ValidatedDescriptor {
        abi_version: descriptor.abi_version,
        metadata,
        metadata_sources,
        extensions,
        create,
        start,
        stop,
        destroy,
    })
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn read_string(value: RcplStr, field: &'static str, path: &Path) -> Result<String, Error> {
    // SAFETY: descriptor strings are borrowed from the loaded library and are
    // valid during validation by ABI contract.
    let value = unsafe { value.as_str() }.map_err(|error| Error::InvalidDescriptor {
        path: path.to_path_buf(),
        reason: format!("invalid {field} string: {error}"),
    })?;
    Ok(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcpl_abi::{
        dependency_flags, PluginDependency, PluginDependencyList, PluginHandlePtr, RcplError,
        RcplStatus, RcplStr, RcplStrList, MAX_ABI_STRING_LEN,
    };

    unsafe extern "C" fn create(
        _host: *const rcpl_abi::HostApi,
        out: *mut PluginHandlePtr,
        _error: *mut RcplError,
    ) -> RcplStatus {
        // SAFETY: the host passes a valid out pointer.
        unsafe { *out = std::ptr::null_mut() };
        rcpl_abi::status::OK
    }

    unsafe extern "C" fn start(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
        rcpl_abi::status::OK
    }

    unsafe extern "C" fn stop(_handle: PluginHandlePtr, _error: *mut RcplError) -> RcplStatus {
        rcpl_abi::status::OK
    }

    unsafe extern "C" fn destroy(_handle: PluginHandlePtr) {}

    fn descriptor() -> PluginDescriptor {
        PluginDescriptor::new(
            ABI_VERSION,
            RcplStr::from_static("com.example.test"),
            RcplStr::from_static("Test plugin"),
            RcplStr::from_static("1.2.3"),
            RcplStr::from_static("A test"),
            RcplStrList::EMPTY,
            RcplStr::from_static("MIT"),
            RcplStr::EMPTY,
            PluginDependencyList::EMPTY,
            RcplStrList::EMPTY,
            create,
            start,
            stop,
            destroy,
        )
    }

    fn validate(descriptor: &PluginDescriptor) -> Result<ValidatedDescriptor, Error> {
        validate_with_requirements(descriptor, &MetadataRequirements::default())
    }

    fn validate_with_requirements(
        descriptor: &PluginDescriptor,
        requirements: &MetadataRequirements,
    ) -> Result<ValidatedDescriptor, Error> {
        // SAFETY: tests use local descriptors with static strings and valid
        // function pointers.
        unsafe {
            validate_descriptor(
                descriptor,
                ABI_VERSION,
                requirements,
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
    }

    #[test]
    fn descriptor_header_is_a_layout_prefix() {
        let descriptor = descriptor();
        // SAFETY: the header is intentionally a prefix of the descriptor; this
        // test verifies that assumption on the current target.
        let header = unsafe {
            (&descriptor as *const PluginDescriptor)
                .cast::<DescriptorHeader>()
                .read()
        };
        assert_eq!(header.magic, descriptor.magic);
        assert_eq!(header.struct_size, descriptor.struct_size);
        assert_eq!(header.abi_version, descriptor.abi_version);
    }

    #[test]
    fn valid_descriptor_is_copied() {
        let descriptor = descriptor();
        // SAFETY: the local descriptor uses static strings and valid functions.
        let validated = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap();
        assert_eq!(validated.metadata.id.as_str(), "com.example.test");
        assert_eq!(validated.metadata.version.to_string(), "1.2.3");
    }

    #[test]
    fn null_descriptor_is_rejected() {
        // SAFETY: null is explicitly handled.
        let error = unsafe {
            validate_descriptor(
                std::ptr::null(),
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(error, Error::InvalidDescriptor { .. }));
    }

    #[test]
    fn incompatible_abi_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.abi_version = AbiVersion::new(2, 0, 0);
        // SAFETY: see valid_descriptor_is_copied.
        let error = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(error, Error::AbiIncompatible { .. }));
    }

    #[test]
    fn missing_entry_point_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.start = None;
        // SAFETY: see valid_descriptor_is_copied.
        let error = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(
            error,
            Error::MissingEntryPoint { entry: "start", .. }
        ));
    }

    #[test]
    fn bad_magic_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.magic = 0;
        // SAFETY: see valid_descriptor_is_copied.
        let error = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(error, Error::InvalidDescriptor { .. }));
    }

    #[test]
    fn host_metadata_requirements_are_applied() {
        let mut descriptor = descriptor();
        descriptor.license = RcplStr::EMPTY;
        let requirements = MetadataRequirements {
            require_license: true,
            ..MetadataRequirements::default()
        };
        // SAFETY: see valid_descriptor_is_copied.
        let error = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &requirements,
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(error, Error::InvalidMetadata { .. }));
    }

    #[test]
    fn invalid_metadata_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.version = RcplStr::from_static("not-semver");
        // SAFETY: see valid_descriptor_is_copied.
        let error = unsafe {
            validate_descriptor(
                &descriptor,
                ABI_VERSION,
                &MetadataRequirements::default(),
                &MetadataResolver::default(),
                Path::new("test.dll"),
            )
        }
        .unwrap_err();
        assert!(matches!(error, Error::InvalidMetadata { .. }));
    }

    #[test]
    fn undersized_descriptor_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.struct_size = 0;
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidDescriptor { .. })
        ));
    }

    #[test]
    fn invalid_utf8_descriptor_string_is_rejected() {
        static INVALID_UTF8: [u8; 1] = [0xFF];
        let mut descriptor = descriptor();
        descriptor.id = RcplStr {
            ptr: INVALID_UTF8.as_ptr(),
            len: INVALID_UTF8.len(),
        };
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidDescriptor { .. })
        ));
    }

    #[test]
    fn oversized_descriptor_string_is_rejected_before_reading() {
        let mut descriptor = descriptor();
        descriptor.id = RcplStr {
            ptr: std::ptr::NonNull::<u8>::dangling().as_ptr(),
            len: MAX_ABI_STRING_LEN + 1,
        };
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidDescriptor { .. })
        ));
    }

    #[test]
    fn oversized_author_list_is_rejected_by_requirements() {
        static AUTHORS: [RcplStr; 2] = [RcplStr::from_static("A"), RcplStr::from_static("B")];
        let mut descriptor = descriptor();
        descriptor.authors = RcplStrList::from_static(&AUTHORS);
        let requirements = MetadataRequirements {
            max_authors: 1,
            ..MetadataRequirements::default()
        };
        match validate_with_requirements(&descriptor, &requirements) {
            Err(Error::InvalidMetadata { source, .. }) => {
                assert!(matches!(
                    source.as_ref(),
                    MetadataError::TooManyAuthors { .. }
                ));
            }
            other => panic!("expected author limit error, got {other:?}"),
        }
    }

    #[test]
    fn null_capability_list_is_rejected() {
        let mut descriptor = descriptor();
        descriptor.capabilities = RcplStrList {
            ptr: std::ptr::null(),
            len: 1,
        };
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidDescriptor { .. })
        ));
    }

    #[test]
    fn unknown_dependency_flags_are_rejected() {
        static DEPENDENCIES: [PluginDependency; 1] = [PluginDependency::new(
            RcplStr::from_static("base"),
            RcplStr::from_static("^1"),
            dependency_flags::KNOWN | 0x8000_0000,
        )];
        let mut descriptor = descriptor();
        descriptor.dependencies = PluginDependencyList::from_static(&DEPENDENCIES);
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidDescriptor { .. })
        ));
    }

    #[test]
    fn malformed_dependency_requirement_is_rejected() {
        static DEPENDENCIES: [PluginDependency; 1] = [PluginDependency::new(
            RcplStr::from_static("base"),
            RcplStr::from_static("not a requirement"),
            0,
        )];
        let mut descriptor = descriptor();
        descriptor.dependencies = PluginDependencyList::from_static(&DEPENDENCIES);
        assert!(matches!(
            validate(&descriptor),
            Err(Error::InvalidMetadata { .. })
        ));
    }

    #[test]
    fn duplicate_dependency_ids_are_rejected() {
        static DEPENDENCIES: [PluginDependency; 2] = [
            PluginDependency::new(RcplStr::from_static("base"), RcplStr::from_static("^1"), 0),
            PluginDependency::new(RcplStr::from_static("base"), RcplStr::from_static("^2"), 0),
        ];
        let mut descriptor = descriptor();
        descriptor.dependencies = PluginDependencyList::from_static(&DEPENDENCIES);
        match validate(&descriptor) {
            Err(Error::InvalidMetadata { source, .. }) => {
                assert!(matches!(
                    source.as_ref(),
                    MetadataError::DuplicateDependency { .. }
                ));
            }
            other => panic!("expected duplicate dependency error, got {other:?}"),
        }
    }
}
