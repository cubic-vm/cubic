use crate::actions::{LoadInstanceAction, ModifyInstanceAction};
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::models::{DataSize, HOST_MEMORY_RESERVE, Instance, MIN_CPUS, ResourceAllocator};
use crate::platform::SpawnMode;
use crate::ssh::PortChecker;
use crate::util::ResourceLock;
use crate::view::ConfirmDialog;
use crate::view::Spinner;
use crate::vm::VmState;
use clap::Parser;
use std::process::Command as ProcessCommand;
use std::sync::Arc;
use std::time::Duration;

/// Start VM instances
///
/// Examples:
///
///   Start the VM instance 'my-instance'
///   $ cubic start my-instance
///
///   Start and wait for the VM instance 'my-instance' to start
///   $ cubic start --wait my-instance
///
///   Start multiple VM instances
///   $ cubic start trixie noble
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct StartCommand {
    /// Pass additional QEMU arguments
    #[clap(long, hide = true)]
    pub qemu_args: Option<String>,
    #[clap(flatten)]
    pub accel: commands::AccelArg,
    /// Wait until the VM instance has started
    #[clap(short, long, default_value_t = false)]
    pub wait: bool,
    #[clap(flatten)]
    pub yes: commands::YesArg,
    #[clap(flatten)]
    pub instances: commands::InstancesArg,
}

impl Command for StartCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let names = self.start(context).await?;
        if self.wait && !names.is_empty() {
            let names = names.join(", ");
            context.get_console().notice(&format!("Started {names}"));
        }
        Ok(0)
    }
}

impl StartCommand {
    /// Starts the instances and returns the names of those it launched.
    pub async fn start(&self, context: &commands::Context) -> Result<Vec<String>> {
        let console = context.get_console();
        self.instances.require_names()?;

        let port_checker = PortChecker::new();

        // Launch virtual machine instances
        let mut instances = Vec::new();
        let mut started = Vec::new();
        for name in &self.instances.value {
            let _lock = ResourceLock::acquire_instances(context, &[name.as_str()])?;
            let instance = &mut LoadInstanceAction::new().run(context, name.as_str())?;
            if !context.get_vm(instance).is_running() {
                if port_checker
                    .is_open(context.get_system(), instance.ssh_port)
                    .await
                {
                    let old_port = instance.ssh_port;
                    let new_port = context.get_system().bind_port()?;
                    ModifyInstanceAction::new().run(context, instance, |instance| {
                        instance.ssh_port = new_port;
                    })?;
                    console.debug(&format!(
                        "Instance '{}' ssh_port {} is taken, reassigned to {}",
                        instance.name, old_port, instance.ssh_port
                    ));
                }

                self.fit_to_host(context, instance)?;

                let command = self.build_vm_command(context, instance);
                let log = context.get_env().get_log_file(&instance.name);
                let system = context.get_system();
                let mut supervisor = system.spawn(command, SpawnMode::Detached(log))?;
                let mut tick = tokio::time::interval(Duration::from_millis(50));
                let launched = loop {
                    tokio::select! {
                        success = supervisor.wait() => break success,
                        _ = tick.tick() => if context.get_vm(instance).is_running() {
                            break true;
                        },
                    }
                };
                if !launched {
                    return Err(Error::StartFailed(instance.name.clone()));
                }
                started.push(instance.name.clone());
            }
            instances.push(instance.clone());
        }

        // Wait for virtual machine instances to be started
        if self.wait {
            let names: Vec<_> = instances.iter().map(|i| i.name.as_str()).collect();
            let text = format!("Starting {}", names.join(", "));
            let _spinner = Spinner::new(Arc::clone(console), text);
            for instance in &instances {
                let vm = context.get_vm(instance);
                let state = loop {
                    match vm.get_state().await {
                        VmState::Starting => tokio::time::sleep(Duration::from_secs(1)).await,
                        state => break state,
                    }
                };
                if matches!(state, VmState::Stopping | VmState::Stopped) {
                    return Err(Error::StartFailed(instance.name.clone()));
                }
            }
        }

        Ok(started)
    }

    fn build_vm_command(&self, context: &commands::Context, instance: &Instance) -> ProcessCommand {
        let mut command = ProcessCommand::new(context.get_system().get_current_exe());
        command.arg("vm").arg(&instance.name);
        command.arg("--accel").arg(self.accel.value.get_name());
        if let Some(args) = &self.qemu_args {
            command.arg(format!("--qemu-args={args}"));
        }
        command.arg("-v");
        command
    }

    /// Offers to shrink an instance that exceeds the host, since QEMU fails to
    /// start it otherwise. Skipped when the host size is unknown.
    fn fit_to_host(&self, context: &commands::Context, instance: &mut Instance) -> Result<()> {
        let console = context.get_console();
        let system = context.get_system();
        let available = system.get_available_memory();
        let host_cpus = system.get_cpu_count();
        let (Some(available), Some(host_cpus)) = (available, host_cpus) else {
            console.debug("Host memory or CPU count is unknown, skipping the size check");
            return Ok(());
        };
        let available = available as usize;

        console.debug(&format!(
            "Instance '{}' requests {} vCPUs and {}, host has {} vCPUs and {} available with {} reserved",
            instance.name,
            instance.cpus,
            instance.mem.to_size(),
            host_cpus,
            DataSize::new(available).to_size(),
            DataSize::new(HOST_MEMORY_RESERVE).to_size(),
        ));

        let mem_fits = available.saturating_sub(HOST_MEMORY_RESERVE) >= instance.mem.get_bytes();
        let cpus_fit = instance.cpus <= host_cpus;

        if mem_fits && cpus_fit {
            return Ok(());
        }

        let (cpus, mem) = ResourceAllocator::get_resources_for_budget(available)
            .ok_or_else(|| Error::NotEnoughHostResources(instance.name.clone()))?;
        let cpus = cpus.min(instance.cpus).min(host_cpus).max(MIN_CPUS);

        let message = format!(
            "Instance '{}' requests {} vCPUs and {} but the host has {} vCPUs and {} available.\nIt can be started with {} vCPUs and {} instead.",
            instance.name,
            instance.cpus,
            instance.mem.to_size(),
            host_cpus,
            DataSize::new(available).to_size(),
            cpus,
            mem.to_size(),
        );

        let question = format!("{message}\nReduce and start?");
        let reduce = if self.yes.value {
            console.warn(&message);
            true
        } else {
            ConfirmDialog::new(&question).confirm(console)?
        };
        if reduce {
            ModifyInstanceAction::new().run(context, instance, |instance| {
                instance.cpus = cpus;
                instance.mem = mem;
            })?;
            Ok(())
        } else {
            Err(Error::NotEnoughHostResources(instance.name.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Context, ContextBuilder};
    use crate::platform::SystemMock;

    const GIB: usize = 1024 * 1024 * 1024;

    fn build_instance() -> Instance {
        Instance {
            name: "test".to_string(),
            cpus: 8,
            mem: DataSize::new(8 * GIB),
            ..Instance::default()
        }
    }

    // Seeds a stopped instance on the given ssh port and hands back a context
    // over a host too small to run it. The run then stops at the memory check,
    // which is the step right after the port reassignment, so a port assertion
    // never depends on what QEMU would have done later.
    fn build_starved_context(system: SystemMock, ssh_port: u16) -> Context {
        let system = system.set_host_resources(GIB as u64, GIB as u64, 8);
        let builder = ContextBuilder::new(system);
        builder.add_instances(vec![Instance {
            ssh_port,
            ..build_instance()
        }]);
        builder.build()
    }

    // Fits the instance from `build_instance` to the host of `system`
    fn fit_to_host(system: SystemMock, args: &[&str]) -> (Result<()>, Instance) {
        let builder = ContextBuilder::new(system);
        builder.add_instances(vec![build_instance()]);
        let context = builder.build();
        let command = StartCommand::try_parse_from(args).unwrap();
        let mut instance = build_instance();
        let result = command.fit_to_host(&context, &mut instance);
        (result, instance)
    }

    #[tokio::test]
    async fn test_starts_the_supervisor_with_its_output_in_the_log() {
        let line = "cubic vm test --accel off --qemu-args=-sandbox on -v";
        let output = b"debug: launched\n";
        let system = SystemMock::new().add_command_output(line, output);
        let mut builder = ContextBuilder::new(system);
        builder.add_instances(vec![build_instance()]);
        let log = builder.get_env().get_log_file("test");
        let system = Arc::clone(builder.get_system());
        let args = ["start", "--accel", "off", "--qemu-args=-sandbox on", "test"];
        let command = StartCommand::try_parse_from(args).unwrap();

        command.run(&builder.build()).await.unwrap();

        assert_eq!(system.get_executed_commands(), vec![line]);
        assert_eq!(system.get_written_file(log), Some(output.to_vec()));
        assert_eq!(system.get_output(), "");
    }

    #[tokio::test]
    async fn test_fails_with_the_error_of_the_supervisor_in_the_log() {
        let line = "cubic vm test --accel auto -v";
        let error = "error: QEMU not found\n";
        let system = SystemMock::new().add_failing_command(line, error);
        let mut builder = ContextBuilder::new(system);
        builder.add_instances(vec![build_instance()]);
        let log = builder.get_env().get_log_file("test");
        let system = Arc::clone(builder.get_system());
        let command = StartCommand::try_parse_from(["start", "test"]).unwrap();

        let result = command.run(&builder.build()).await;

        assert!(matches!(result, Err(Error::StartFailed(name)) if name == "test"));
        assert_eq!(
            system.get_written_file(log),
            Some(error.as_bytes().to_vec())
        );
    }

    #[tokio::test]
    async fn test_wait_fails_when_the_instance_is_stopping() {
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"stopping\"}\n";
        let mut builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![build_instance()]);
        let socket = builder.get_env().get_api_socket("test");
        builder.get_system().insert_socket(socket, reply);
        let system = Arc::clone(builder.get_system());
        let command = StartCommand::try_parse_from(["start", "--wait", "test"]).unwrap();

        let result = command.run(&builder.build()).await;

        assert!(matches!(result, Err(Error::StartFailed(name)) if name == "test"));
        assert!(system.get_executed_commands().is_empty());
    }

    #[tokio::test]
    async fn test_reassigns_an_ssh_port_that_is_taken() {
        let context = build_starved_context(SystemMock::new().add_open_port(22000), 22000);
        let command = StartCommand::try_parse_from(["start", "--yes", "test"]).unwrap();

        assert!(matches!(
            command.run(&context).await,
            Err(Error::NotEnoughHostResources(_))
        ));
        // Read back from the config, so the new port has to have been written
        // rather than only set on the instance in hand.
        let instance = LoadInstanceAction::new().read(&context, "test").unwrap();
        assert_ne!(instance.ssh_port, 22000);
    }

    #[tokio::test]
    async fn test_keeps_an_ssh_port_that_is_free() {
        let context = build_starved_context(SystemMock::new(), 22000);
        let command = StartCommand::try_parse_from(["start", "--yes", "test"]).unwrap();

        assert!(matches!(
            command.run(&context).await,
            Err(Error::NotEnoughHostResources(_))
        ));
        let instance = LoadInstanceAction::new().read(&context, "test").unwrap();
        assert_eq!(instance.ssh_port, 22000);
    }

    #[test]
    fn test_keeps_size_when_memory_is_available() {
        let system = SystemMock::new().set_host_resources((16 * GIB) as u64, (16 * GIB) as u64, 8);

        let (result, instance) = fit_to_host(system, &["start", "--yes", "test"]);

        result.unwrap();
        assert_eq!(instance.cpus, 8);
        assert_eq!(instance.mem.get_bytes(), 8 * GIB);
    }

    #[test]
    fn test_reduces_cpus_when_cpus_alone_exceed_the_host() {
        let system = SystemMock::new().set_host_resources((32 * GIB) as u64, (32 * GIB) as u64, 4);

        let (result, instance) = fit_to_host(system, &["start", "--yes", "test"]);

        result.unwrap();
        assert_eq!(instance.cpus, 4);
    }

    #[test]
    fn test_reduces_size_to_fit_available_memory() {
        // 5 GiB available minus the 1 GiB reserve leaves a 4 GiB budget.
        let system = SystemMock::new().set_host_resources((16 * GIB) as u64, (5 * GIB) as u64, 8);

        let (result, instance) = fit_to_host(system, &["start", "--yes", "test"]);

        result.unwrap();
        assert_eq!(instance.cpus, 8);
        assert_eq!(instance.mem.get_bytes(), 4 * GIB);
    }

    #[test]
    fn test_reduces_size_when_the_user_confirms() {
        let system = SystemMock::new().set_host_resources((16 * GIB) as u64, (5 * GIB) as u64, 8);
        system.push_input("y");

        let (result, instance) = fit_to_host(system, &["start", "test"]);

        result.unwrap();
        assert_eq!(instance.mem.get_bytes(), 4 * GIB);
    }

    #[test]
    fn test_errors_when_the_user_declines() {
        let system = SystemMock::new().set_host_resources((16 * GIB) as u64, (5 * GIB) as u64, 8);
        system.push_input("n");

        let (result, instance) = fit_to_host(system, &["start", "test"]);

        assert!(matches!(
            result,
            Err(Error::NotEnoughHostResources(name)) if name == "test"
        ));
        // The instance keeps its size, the reduction is only applied on accept.
        assert_eq!(instance.mem.get_bytes(), 8 * GIB);
    }

    #[test]
    fn test_errors_when_nothing_fits() {
        let system = SystemMock::new().set_host_resources((16 * GIB) as u64, GIB as u64, 8);

        let (result, _) = fit_to_host(system, &["start", "--yes", "test"]);

        assert!(matches!(
            result,
            Err(Error::NotEnoughHostResources(name)) if name == "test"
        ));
    }
}
