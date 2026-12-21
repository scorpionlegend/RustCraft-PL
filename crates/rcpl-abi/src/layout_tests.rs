use crate::{
    AbiVersion, HostApi, PluginDependency, PluginDependencyList, PluginDescriptor, RcplError,
    RcplStr, RcplStrList,
};
use core::mem::{align_of, size_of, MaybeUninit};

macro_rules! offset_of {
    ($ty:ty, $field:ident) => {{
        let value = MaybeUninit::<$ty>::uninit();
        let base = value.as_ptr();
        // SAFETY: addr_of! computes a field address without reading the
        // uninitialized value or creating a reference to it.
        unsafe { core::ptr::addr_of!((*base).$field) as usize - base as usize }
    }};
}

#[cfg(target_pointer_width = "64")]
#[test]
fn c_layout_conforms_on_64_bit_targets() {
    assert_eq!(size_of::<AbiVersion>(), 12);
    assert_eq!(align_of::<AbiVersion>(), 4);
    assert_eq!(offset_of!(AbiVersion, major), 0);
    assert_eq!(offset_of!(AbiVersion, minor), 4);
    assert_eq!(offset_of!(AbiVersion, patch), 8);

    assert_eq!(size_of::<RcplStr>(), 16);
    assert_eq!(align_of::<RcplStr>(), 8);
    assert_eq!(offset_of!(RcplStr, ptr), 0);
    assert_eq!(offset_of!(RcplStr, len), 8);
    assert_eq!(size_of::<RcplStrList>(), 16);
    assert_eq!(align_of::<RcplStrList>(), 8);
    assert_eq!(offset_of!(RcplStrList, ptr), 0);
    assert_eq!(offset_of!(RcplStrList, len), 8);

    assert_eq!(size_of::<PluginDependency>(), 40);
    assert_eq!(align_of::<PluginDependency>(), 8);
    assert_eq!(offset_of!(PluginDependency, id), 0);
    assert_eq!(offset_of!(PluginDependency, version_requirement), 16);
    assert_eq!(offset_of!(PluginDependency, flags), 32);
    assert_eq!(size_of::<PluginDependencyList>(), 16);
    assert_eq!(align_of::<PluginDependencyList>(), 8);

    assert_eq!(size_of::<RcplError>(), 264);
    assert_eq!(align_of::<RcplError>(), 4);

    assert_eq!(size_of::<HostApi>(), 96);
    assert_eq!(align_of::<HostApi>(), 8);
    assert_eq!(offset_of!(HostApi, struct_size), 0);
    assert_eq!(offset_of!(HostApi, abi_version), 8);
    assert_eq!(offset_of!(HostApi, host_context), 24);
    assert_eq!(offset_of!(HostApi, log), 32);
    assert_eq!(offset_of!(HostApi, emit_event), 40);
    assert_eq!(offset_of!(HostApi, acquire_service), 48);
    assert_eq!(offset_of!(HostApi, release_service), 56);

    assert_eq!(size_of::<PluginDescriptor>(), 240);
    assert_eq!(align_of::<PluginDescriptor>(), 8);
    assert_eq!(offset_of!(PluginDescriptor, magic), 0);
    assert_eq!(offset_of!(PluginDescriptor, struct_size), 8);
    assert_eq!(offset_of!(PluginDescriptor, abi_version), 16);
    assert_eq!(offset_of!(PluginDescriptor, id), 32);
    assert_eq!(offset_of!(PluginDescriptor, name), 48);
    assert_eq!(offset_of!(PluginDescriptor, version), 64);
    assert_eq!(offset_of!(PluginDescriptor, description), 80);
    assert_eq!(offset_of!(PluginDescriptor, authors), 96);
    assert_eq!(offset_of!(PluginDescriptor, license), 112);
    assert_eq!(offset_of!(PluginDescriptor, homepage), 128);
    assert_eq!(offset_of!(PluginDescriptor, dependencies), 144);
    assert_eq!(offset_of!(PluginDescriptor, capabilities), 160);
    assert_eq!(offset_of!(PluginDescriptor, create), 176);
    assert_eq!(offset_of!(PluginDescriptor, start), 184);
    assert_eq!(offset_of!(PluginDescriptor, stop), 192);
    assert_eq!(offset_of!(PluginDescriptor, destroy), 200);
}

#[cfg(target_pointer_width = "32")]
#[test]
fn c_layout_conforms_on_32_bit_targets() {
    assert_eq!(size_of::<AbiVersion>(), 12);
    assert_eq!(align_of::<AbiVersion>(), 4);
    assert_eq!(offset_of!(AbiVersion, major), 0);
    assert_eq!(offset_of!(AbiVersion, minor), 4);
    assert_eq!(offset_of!(AbiVersion, patch), 8);

    assert_eq!(size_of::<RcplStr>(), 8);
    assert_eq!(align_of::<RcplStr>(), 4);
    assert_eq!(offset_of!(RcplStr, ptr), 0);
    assert_eq!(offset_of!(RcplStr, len), 4);
    assert_eq!(size_of::<RcplStrList>(), 8);
    assert_eq!(align_of::<RcplStrList>(), 4);
    assert_eq!(offset_of!(RcplStrList, ptr), 0);
    assert_eq!(offset_of!(RcplStrList, len), 4);

    assert_eq!(size_of::<PluginDependency>(), 24);
    assert_eq!(align_of::<PluginDependency>(), 4);
    assert_eq!(offset_of!(PluginDependency, id), 0);
    assert_eq!(offset_of!(PluginDependency, version_requirement), 8);
    assert_eq!(offset_of!(PluginDependency, flags), 16);
    assert_eq!(size_of::<PluginDependencyList>(), 8);
    assert_eq!(align_of::<PluginDependencyList>(), 4);

    assert_eq!(size_of::<RcplError>(), 264);
    assert_eq!(align_of::<RcplError>(), 4);

    assert_eq!(size_of::<HostApi>(), 52);
    assert_eq!(align_of::<HostApi>(), 4);
    assert_eq!(offset_of!(HostApi, struct_size), 0);
    assert_eq!(offset_of!(HostApi, abi_version), 4);
    assert_eq!(offset_of!(HostApi, host_context), 16);
    assert_eq!(offset_of!(HostApi, log), 20);
    assert_eq!(offset_of!(HostApi, emit_event), 24);
    assert_eq!(offset_of!(HostApi, acquire_service), 28);
    assert_eq!(offset_of!(HostApi, release_service), 32);

    assert_eq!(size_of::<PluginDescriptor>(), 128);
    assert_eq!(align_of::<PluginDescriptor>(), 8);
    assert_eq!(offset_of!(PluginDescriptor, magic), 0);
    assert_eq!(offset_of!(PluginDescriptor, struct_size), 8);
    assert_eq!(offset_of!(PluginDescriptor, abi_version), 12);
    assert_eq!(offset_of!(PluginDescriptor, id), 24);
    assert_eq!(offset_of!(PluginDescriptor, name), 32);
    assert_eq!(offset_of!(PluginDescriptor, version), 40);
    assert_eq!(offset_of!(PluginDescriptor, description), 48);
    assert_eq!(offset_of!(PluginDescriptor, authors), 56);
    assert_eq!(offset_of!(PluginDescriptor, license), 64);
    assert_eq!(offset_of!(PluginDescriptor, homepage), 72);
    assert_eq!(offset_of!(PluginDescriptor, dependencies), 80);
    assert_eq!(offset_of!(PluginDescriptor, capabilities), 88);
    assert_eq!(offset_of!(PluginDescriptor, create), 96);
    assert_eq!(offset_of!(PluginDescriptor, start), 100);
    assert_eq!(offset_of!(PluginDescriptor, stop), 104);
    assert_eq!(offset_of!(PluginDescriptor, destroy), 108);
}
