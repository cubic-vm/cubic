use crate::cloudinit::CloudInitImageFactory;
use crate::commands::{Accel, Context};
use crate::error::{Error, Result};
use crate::models::{Arch, Instance};
use crate::qemu::{
    QemuAccelerator, QemuFirmware, QemuInstall, QemuPathBuilder, QemuSystem, SOFTWARE_ACCEL,
};
use crate::util::{CommandLine, SystemCommand};

pub struct StartInstanceAction {
    instance: Instance,
}

impl StartInstanceAction {
    pub fn new(instance: &Instance) -> Self {
        Self {
            instance: instance.clone(),
        }
    }

    pub async fn run(
        &mut self,
        context: &Context,
        qemu_args: &Option<String>,
        accel: Accel,
    ) -> Result<()> {
        let console = context.get_console();
        let monitor = context.get_env().get_monitor_socket(&self.instance.name);
        if context.get_monitor(monitor, &self.instance).is_running() {
            return Ok(());
        }

        let host_arch = Arch::get_host();
        self.check_accel_arch(accel, host_arch)?;

        let env = context.get_env();
        let system = context.get_system();
        CloudInitImageFactory.create(system, env, &self.instance)?;

        let mut qemu_system = QemuSystem::from(system, self.instance.arch)?;

        let path_builder = QemuPathBuilder::new(system);
        console.debug(&format!(
            "Searching for QEMU in: {}",
            path_builder
                .get_dirs()
                .iter()
                .map(|dir| dir.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let install = QemuInstall::find(system, path_builder.get_dirs());
        match &install {
            Some(install) => console.debug(&format!(
                "Found QEMU install at '{}'",
                install.get_prefix().display()
            )),
            None => console.debug("No QEMU install found"),
        }

        let firmware = QemuFirmware::locate(system, path_builder.get_dirs(), self.instance.arch)
            .ok_or(Error::QemuNotFound)?;
        console.debug(&format!("Using firmware '{}'", firmware.display()));
        qemu_system.set_firmware(&firmware);

        let module_dir = install
            .as_ref()
            .and_then(|install| install.find_module_dir());
        let datadir = install.as_ref().and_then(|install| install.find_datadir());
        match &module_dir {
            Some(module_dir) => {
                console.debug(&format!("Using module dir '{}'", module_dir.display()));
                qemu_system.set_module_dir(module_dir);
            }
            None => console.debug("No module dir found"),
        }
        match &datadir {
            Some(datadir) => {
                console.debug(&format!("Using data dir '{}'", datadir.display()));
                qemu_system.add_datadir(datadir);
            }
            None => console.debug("No data dir found"),
        }

        let accelerator = match accel {
            Accel::Off => SOFTWARE_ACCEL,
            Accel::Auto | Accel::On => QemuAccelerator::get_host_accelerator(),
        };
        console.debug(&format!(
            "Using accelerator '{}' with CPU model '{}'",
            accelerator,
            QemuSystem::get_cpu(accelerator)
        ));
        qemu_system.set_accelerator(accelerator);

        qemu_system.set_cpus(self.instance.cpus);
        qemu_system.set_memory(self.instance.mem.get_bytes() as u64);
        qemu_system.set_console(&env.get_console_socket(&self.instance.name));
        qemu_system.add_disk(&env.get_instance_image_file(&self.instance.name));
        qemu_system.add_iso(&env.get_cloud_init_file(&self.instance.name));
        qemu_system.set_network(
            &self.instance.hostfwd,
            self.instance.ssh_port,
            self.instance.isolate,
        );
        if let Some(args) = qemu_args {
            qemu_system.set_qemu_args(args);
        }
        qemu_system.set_pid_file(&env.get_qemu_pid_file(&self.instance.name));

        qemu_system.add_monitor("monitor", &env.get_monitor_socket(&self.instance.name));
        qemu_system.add_monitor("qemu", &env.get_qemu_socket(&self.instance.name));

        let command = qemu_system.build_command();
        console.debug(&command.get_command());
        SystemCommand::new(command)
            .run(system)
            .await
            .map(|_| ())
            .map_err(QemuSystem::map_error)
    }

    // An accelerator runs guest code on the host CPU, so it needs both archs to
    // be the same. Say so before the start does any work.
    fn check_accel_arch(&self, accel: Accel, host_arch: Arch) -> Result<()> {
        if accel == Accel::On && self.instance.arch != host_arch {
            return Err(Error::ArchMismatch(
                self.instance.name.clone(),
                self.instance.arch,
                host_arch,
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_action(guest_arch: Arch) -> StartInstanceAction {
        StartInstanceAction::new(&Instance {
            name: "test".to_string(),
            arch: guest_arch,
            ..Instance::default()
        })
    }

    #[test]
    fn test_accel_on_fails_when_the_guest_arch_differs_from_the_host() {
        let result = build_action(Arch::ARM64).check_accel_arch(Accel::On, Arch::AMD64);

        assert!(matches!(
            result,
            Err(Error::ArchMismatch(ref name, Arch::ARM64, Arch::AMD64)) if name == "test"
        ));
    }

    #[test]
    fn test_accel_on_passes_the_check_on_the_host_arch() {
        assert!(
            build_action(Arch::AMD64)
                .check_accel_arch(Accel::On, Arch::AMD64)
                .is_ok()
        );
    }

    #[test]
    fn test_accel_auto_passes_the_check_on_a_foreign_arch() {
        assert!(
            build_action(Arch::ARM64)
                .check_accel_arch(Accel::Auto, Arch::AMD64)
                .is_ok()
        );
    }
}
