use crate::cloudinit::CloudInitImageFactory;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::models::Instance;
use crate::platform::Hypervisor;
use crate::qemu::{QemuFirmware, QemuInstall, QemuPathBuilder, QemuSystem};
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
        hypervisor: Hypervisor,
    ) -> Result<()> {
        let console = context.get_console();
        let monitor = context.get_env().get_monitor_socket(&self.instance.name);
        if context.get_monitor(monitor, &self.instance).is_running() {
            return Ok(());
        }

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

        qemu_system.set_hypervisor(hypervisor);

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
}
