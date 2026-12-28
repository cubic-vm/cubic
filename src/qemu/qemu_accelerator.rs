use crate::platform::System;
use crate::qemu::SOFTWARE_ACCEL;

pub struct QemuAccelerator;

impl QemuAccelerator {
    pub fn get_host_accelerator() -> &'static str {
        if cfg!(any(target_os = "linux", target_os = "android")) {
            "kvm"
        } else if cfg!(any(target_os = "macos", target_os = "ios")) {
            "hvf"
        } else if cfg!(target_os = "windows") {
            "whpx"
        } else if cfg!(any(
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "openbsd",
            target_os = "netbsd"
        )) {
            "nvmm"
        } else {
            SOFTWARE_ACCEL
        }
    }

    // What the user can turn on to get hardware acceleration on this host. A
    // snap reaches /dev/kvm through an interface that is not connected on
    // install, which hides the device whatever the user belongs to.
    pub fn get_enable_hints(system: &dyn System) -> Vec<&'static str> {
        let mut hints = Vec::new();
        if system.read_env_var("SNAP").is_some() {
            hints.push("Connect the kvm interface with sudo snap connect cubic:kvm.");
        }
        hints.push(Self::get_platform_hint());
        hints
    }

    fn get_platform_hint() -> &'static str {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            "Install QEMU from Homebrew to get the hypervisor entitlement."
        } else if cfg!(target_os = "windows") {
            "Enable virtualization in UEFI/BIOS and the Windows Hypervisor Platform."
        } else if cfg!(any(
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "openbsd",
            target_os = "netbsd"
        )) {
            "Enable virtualization in UEFI/BIOS and load the nvmm module."
        } else {
            "Enable virtualization in UEFI/BIOS and add your user to the kvm group."
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::SystemMock;

    #[test]
    fn test_get_enable_hints_asks_a_snap_to_connect_the_interface_first() {
        let system = SystemMock::new().add_env_var("SNAP", "/snap/cubic/current");

        let hints = QemuAccelerator::get_enable_hints(&system);

        assert_eq!(hints.len(), 2);
        assert!(hints[0].contains("snap connect cubic:kvm"));
    }

    #[test]
    fn test_get_enable_hints_names_the_platform_alone_off_snap() {
        let hints = QemuAccelerator::get_enable_hints(&SystemMock::new());

        assert_eq!(hints.len(), 1);
        assert!(!hints[0].contains("snap"));
    }
}
