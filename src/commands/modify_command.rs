use crate::actions::{LoadInstanceAction, ModifyInstanceAction};
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::models::{DataSize, PortForward, ResourceAllocator};
use crate::qemu::QemuImg;
use crate::util::ResourceLock;
use clap::{ArgAction, Parser};

/// Modify a VM instance
///
/// Use this command to change the settings of an existing VM instance (vCPU, memory,
/// disk, etc.). Port forwarding rules (--port/--rm-port) take effect immediately if
/// the instance is running. All other changes are applied on the next (re-)start of
/// the VM instance.
///
/// Examples:
///
///   Assign 8 vCPUs to a VM instance:
///   $ cubic modify example1 --cpus 8
///
///   Assign 10 GiB of RAM to a VM instance:
///   $ cubic modify example2 --memory 10G
///
///   Assign 200 GiB of storage to a VM instance:
///   $ cubic modify example3 --disk 200G
///
///   Forward the VM instance's SSH port (TCP port 22) to the host on port 2222:
///   $ cubic modify example4 --port 2222:22
///
///   Forward the VM instance's DNS port (UDP port 53) to the host on port 5353:
///   $ cubic modify example5 --port 127.0.0.1:5353:53/udp
///
///   Remove DNS port forwarding rule:
///   $ cubic modify example6 --rm-port 127.0.0.1:5353:53/udp
///
///   Deny network access (host, LAN, internet, ...) of a VM instance:
///   $ cubic modify example7 --isolate
///
///   Allow network connection of a VM instance:
///   $ cubic modify example8 --no-isolate
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct ModifyCommand {
    #[clap(flatten)]
    instance: commands::InstanceArg,
    /// Number of vCPUs for the virtual machine instance
    #[clap(short, long)]
    cpus: Option<u16>,
    /// Memory size of the virtual machine instance (e.g. 1G for 1 gigabyte)
    #[clap(alias = "mem", short, long)]
    memory: Option<DataSize>,
    /// Disk size of the virtual machine instance  (e.g. 10G for 10 gigabytes)
    #[clap(short, long)]
    disk: Option<DataSize>,
    /// Add port forwarding rule (format: [host_ip:][host_port:]guest_port[/(udp|tcp)], e.g. -p 8000 or -p 5353:53/udp)
    #[clap(short, long)]
    port: Vec<PortForward>,
    /// Remove port forwarding rule (e.g. -P 8000 or -P 8000:80)
    #[clap(short = 'P', long)]
    rm_port: Vec<PortForward>,
    /// Isolate VM instance from network
    #[clap(long, overrides_with = "no_isolate", action = ArgAction::SetTrue)]
    isolate: bool,
    /// Do not isolate VM instance from network (default)
    #[clap(long, overrides_with = "isolate", action = ArgAction::SetTrue)]
    no_isolate: bool,
}

impl Command for ModifyCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let console = context.get_console();
        let _lock = ResourceLock::acquire_instances(context, &[self.instance.value.as_str()])?;
        let mut instance = LoadInstanceAction::new().run(context, self.instance.value.as_str())?;

        let vm = context.get_vm(&instance);
        let is_running = vm.is_running();

        if is_running {
            for fwd in &self.rm_port {
                vm.remove_port_forward(fwd).await?;
            }
            for fwd in &self.port {
                vm.add_port_forward(fwd).await?;
            }
            console.info("Changes may require a restart to take effect.");
        }

        if let Some(cpus) = &self.cpus {
            instance.cpus = *cpus;
        }

        if let Some(memory) = &self.memory {
            instance.mem = memory.clone();
        }

        let mut disk = self.disk.clone();
        for warning in ResourceAllocator::enforce_minimums(
            &mut instance.cpus,
            &mut instance.mem,
            disk.as_mut(),
        ) {
            console.warn(&warning);
        }

        if let Some(disk) = &disk {
            if is_running {
                return Err(Error::InstanceNotStopped(instance.name.to_string()));
            }

            let image = context.get_env().get_instance_image_file(&instance.name);
            let qemu_img = QemuImg::new(context.get_system());
            // Without image info, qemu-img resize still refuses to shrink
            let info = qemu_img.get_image_info(&image).await;
            let size = info.map_or(0, |info| info.virtual_size.get_bytes());
            if size > disk.get_bytes() {
                return Err(Error::CannotShrinkDisk(instance.name.to_string()));
            }

            if size != disk.get_bytes() {
                qemu_img.resize(&image, disk.get_bytes() as u64).await?;
            }
        }

        if self.isolate {
            instance.isolate = true;
        } else if self.no_isolate {
            instance.isolate = false;
        }

        instance.hostfwd.append(&mut self.port.clone());
        instance.hostfwd.retain(|p| !self.rm_port.contains(p));

        let cpus = instance.cpus;
        let mem = instance.mem.clone();
        let isolate = instance.isolate;
        let hostfwd = instance.hostfwd.clone();
        ModifyInstanceAction::new().run(context, &mut instance, |instance| {
            instance.cpus = cpus;
            instance.mem = mem;
            instance.isolate = isolate;
            instance.hostfwd = hostfwd;
        })?;
        console.notice(&format!("Modified {}", instance.name));
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::{Environment, Instance};
    use crate::platform::SystemMock;
    use std::sync::Arc;

    const GIB: usize = 1024 * 1024 * 1024;

    #[tokio::test]
    async fn test_modify_stopped_instance_confirms_the_change() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            cpus: 2,
            mem: DataSize::new(GIB),
            ..Instance::default()
        }]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        ModifyCommand::try_parse_from(["modify", "test", "--cpus", "2"])
            .unwrap()
            .run(&context)
            .await
            .unwrap();

        assert_eq!(system.get_output(), "Modified test\n");
    }

    #[tokio::test]
    async fn test_modify_running_instance_notes_restart() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            cpus: 2,
            mem: DataSize::new(GIB),
            ..Instance::default()
        }]);
        builder.set_running(&["test"]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        ModifyCommand::try_parse_from(["modify", "test", "--cpus", "2"])
            .unwrap()
            .run(&context)
            .await
            .unwrap();

        let expected = "info: Changes may require a restart to take effect.\nModified test\n";
        assert_eq!(system.get_output(), expected);
    }

    #[tokio::test]
    async fn test_modify_running_instance_port_attempts_live_apply() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        let env = Environment::default();
        let system = Arc::clone(builder.get_system());
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":1}\n";
        system.insert_socket(env.get_api_socket("test"), reply);
        let context = builder.build();

        ModifyCommand::try_parse_from(["modify", "test", "--port", "8080:80"])
            .unwrap()
            .run(&context)
            .await
            .unwrap();

        let request = system.get_socket_output(env.get_api_socket("test"));
        assert!(request.contains(r#""method":"get-api-version""#));
        assert!(request.contains(r#""method":"add-port-forward""#));
    }

    #[tokio::test]
    async fn test_modify_rejects_a_smaller_disk() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        builder.add_image_info("test", 0, 4 * GIB as u64, &[]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        let result = ModifyCommand::try_parse_from(["modify", "test", "--disk", "2G"])
            .unwrap()
            .run(&context)
            .await;

        assert!(matches!(result, Err(Error::CannotShrinkDisk(name)) if name == "test"));
        let commands = system.get_executed_commands();
        assert!(!commands.iter().any(|c| c.starts_with("qemu-img resize")));
    }

    #[tokio::test]
    async fn test_modify_keeps_a_disk_of_the_same_size() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        builder.add_image_info("test", 0, 4 * GIB as u64, &[]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        ModifyCommand::try_parse_from(["modify", "test", "--disk", "4G"])
            .unwrap()
            .run(&context)
            .await
            .unwrap();

        let commands = system.get_executed_commands();
        assert!(!commands.iter().any(|c| c.starts_with("qemu-img resize")));
    }
}
