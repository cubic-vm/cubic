use crate::actions::{LoadInstanceAction, ModifyInstanceAction, StartInstanceAction};
use crate::commands::{self, Accel, Command};
use crate::error::{Error, Result};
use crate::models::{Arch, Instance};
use crate::qemu::QemuAccelerator;
use crate::ssh::{GuestOsReader, SshClient, SshSession};
use crate::vm::VmServer;
use clap::Parser;
use std::cell::Cell;
use std::convert::Infallible;
use std::time::Duration;

const LOGIN_RETRY_DELAY: Duration = Duration::from_secs(1);

#[derive(Parser)]
#[clap(hide = true)]
pub struct VmCommand {
    #[clap(long)]
    pub qemu_args: Option<String>,
    #[clap(flatten)]
    pub accel: commands::AccelArg,
    #[clap(flatten)]
    pub instance: commands::InstanceArg,
}

impl Command for VmCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let name = self.instance.value.as_str();
        let console = context.get_console();
        console.notice(&format!("Starting VM instance '{name}'"));
        let instance = LoadInstanceAction::new().run(context, name)?;
        let Some(server) = VmServer::bind(context, &instance)? else {
            return Ok(0);
        };
        let is_up = Cell::new(false);
        tokio::select! {
            result = self.run_qemu(context, &instance, &is_up) => {
                result?;
                console.notice(&format!("Stopped VM instance '{name}'"));
                Ok(0)
            }
            never = server.run() => match never {},
            never = self.wait_for_login(context, &instance, &server, &is_up) => match never {},
        }
    }
}

impl VmCommand {
    async fn run_qemu(
        &self,
        context: &commands::Context,
        instance: &Instance,
        is_up: &Cell<bool>,
    ) -> Result<()> {
        let console = context.get_console();
        let accel = match self.accel.value {
            Accel::Auto if instance.arch != Arch::get_host() => Accel::Off,
            accel => accel,
        };
        let mut action = StartInstanceAction::new(instance);
        match action.run(context, &self.qemu_args, accel).await {
            Err(Error::SystemCommandFailed(_, _, reason))
                if accel == Accel::Auto && !is_up.get() =>
            {
                console.debug(&format!("Hardware acceleration failed: {}", reason.trim()));
                let mut lines = vec!["Hardware acceleration failed, using software emulation."];
                lines.extend(QemuAccelerator::get_enable_hints(context.get_system()));
                console.warn(&lines.join("\n"));
                action.run(context, &self.qemu_args, Accel::Off).await
            }
            result => result,
        }
    }

    async fn wait_for_login(
        &self,
        context: &commands::Context,
        instance: &Instance,
        server: &VmServer<'_>,
        is_up: &Cell<bool>,
    ) -> Infallible {
        let console = context.get_console();
        let first_boot = instance.first_boot;
        let mut instance = instance.clone();
        let ssh = SshClient::new(context);

        let login = loop {
            if !is_up.get() {
                let socket = context.get_env().get_qemu_socket(&instance.name);
                is_up.set(context.get_monitor(socket, &instance).is_ready().await);
            }
            match ssh.try_login(&mut instance).await {
                Ok(None) if first_boot => {}
                Ok(session) => break Ok(session),
                Err(Error::SshConnectionFailed(..) | Error::SshPortNotReady(_)) => {}
                Err(error) => break Err(error),
            }
            tokio::time::sleep(LOGIN_RETRY_DELAY).await;
        };
        let result = match login {
            Ok(Some(session)) => self.prepare_guest(context, &session, &mut instance).await,
            other => other.map(|_| ()),
        };
        if let Err(error) = result {
            console.error(&error.to_string());
        }
        server.set_running();
        std::future::pending().await
    }

    async fn prepare_guest(
        &self,
        context: &commands::Context,
        session: &SshSession,
        instance: &mut Instance,
    ) -> Result<()> {
        let name = instance.name.clone();
        let mut ssh = SshClient::new(context);
        if let Ok(channel) = ssh.open_session_channel(session, &name).await {
            GuestOsReader::new(context).refresh(channel, instance).await;
        }
        if !instance.first_boot {
            return Ok(());
        }

        if let Some(cmd) = &instance.execute {
            ssh.set_cmd(Some(cmd.clone()));
            let channel = ssh.open_session_channel(session, &name).await?;
            match ssh.shell(&name, channel).await? {
                0 => {}
                255 => return Err(Error::SshConnectionLost(name)),
                code => {
                    let message = format!("Setup commands failed with exit code {code}");
                    context.get_console().error(&message);
                }
            }
        }
        ModifyInstanceAction::new().run(context, instance, |instance| {
            instance.first_boot = false;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{ContextBuilder, QMP_REPLIES};
    use crate::error::Error;
    use crate::models::{Arch, Instance};
    use crate::platform::SystemMock;
    use futures_util::FutureExt;
    use std::sync::Arc;

    fn build_system() -> SystemMock {
        SystemMock::new()
            .add_env_var("CUBIC_QEMU_FW_AMD64", "/fw/OVMF.fd")
            .add_env_var("CUBIC_QEMU_FW_ARM64", "/fw/AAVMF.fd")
    }

    async fn run_qemu(
        system: SystemMock,
        accel: &str,
        arch: Arch,
        is_up: bool,
    ) -> (Result<()>, Arc<SystemMock>) {
        let builder = ContextBuilder::new(system);
        let system = Arc::clone(builder.get_system());
        let instance = Instance {
            name: "test".to_string(),
            arch,
            ..Instance::default()
        };
        let command = VmCommand::try_parse_from(["vm", "--accel", accel, "test"]).unwrap();
        let is_up = Cell::new(is_up);
        let context = builder.build();
        let result = command.run_qemu(&context, &instance, &is_up).await;
        (result, system)
    }

    async fn build_failing_system() -> SystemMock {
        let (_, system) = run_qemu(build_system(), "on", Arch::get_host(), false).await;
        let executed = system.get_executed_commands();
        build_system().add_failing_command(&executed[0], "no accelerator")
    }

    #[tokio::test]
    async fn test_accel_auto_retries_on_tcg_after_an_early_failure() {
        let system = build_failing_system().await;

        let (_, system) = run_qemu(system, "auto", Arch::get_host(), false).await;

        let executed = system.get_executed_commands();
        assert_eq!(executed.len(), 2);
        assert!(!executed[0].contains("-accel tcg"));
        assert!(executed[1].contains("-cpu max -accel tcg"));
        let output = system.get_output();
        assert!(output.contains("Hardware acceleration failed, using software emulation."));
    }

    #[tokio::test]
    async fn test_reports_a_failure_without_a_retry() {
        for (accel, is_up) in [("on", false), ("auto", true)] {
            let system = build_failing_system().await;

            let (result, system) = run_qemu(system, accel, Arch::get_host(), is_up).await;

            let failed = matches!(result, Err(Error::SystemCommandFailed(..)));
            assert!(failed, "{accel}");
            assert_eq!(system.get_executed_commands().len(), 1, "{accel}");
        }
    }

    #[tokio::test]
    async fn test_accel_auto_reports_a_missing_qemu_at_once() {
        let (result, system) = run_qemu(build_system(), "auto", Arch::get_host(), false).await;

        assert!(matches!(result, Err(Error::QemuNotFound)));
        assert_eq!(system.get_executed_commands().len(), 1);
    }

    #[tokio::test]
    async fn test_accel_auto_runs_a_foreign_arch_on_tcg() {
        let foreign = match Arch::get_host() {
            Arch::AMD64 => Arch::ARM64,
            Arch::ARM64 => Arch::AMD64,
        };

        let (_, system) = run_qemu(build_system(), "auto", foreign, false).await;

        let executed = system.get_executed_commands();
        assert_eq!(executed.len(), 1);
        assert!(executed[0].contains("-accel tcg"));
    }

    #[tokio::test]
    async fn test_wait_for_login_notices_that_qemu_is_up() {
        let mut builder = ContextBuilder::new(SystemMock::new());
        let socket = builder.get_env().get_qemu_socket("test");
        builder.get_system().insert_socket(socket, QMP_REPLIES);
        let context = builder.build();
        let instance = Instance {
            name: "test".to_string(),
            ..Instance::default()
        };
        let server = VmServer::bind(&context, &instance).unwrap().unwrap();
        let command = VmCommand::try_parse_from(["vm", "test"]).unwrap();
        let is_up = Cell::new(false);

        let wait = command.wait_for_login(&context, &instance, &server, &is_up);

        assert!(wait.now_or_never().is_none());
        assert!(is_up.get());
    }

    #[tokio::test]
    async fn test_runs_qemu_for_the_instance() {
        let system = SystemMock::new().add_env_var("CUBIC_QEMU_FW_AMD64", "/fw/OVMF.fd");
        let mut builder = ContextBuilder::new(system);
        let monitor = builder.get_env().get_monitor_socket("test");
        let qemu = builder.get_env().get_qemu_socket("test");
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            arch: Arch::AMD64,
            ..Instance::default()
        }]);
        let system = Arc::clone(builder.get_system());
        let args = ["vm", "--accel", "off", "--qemu-args=-sandbox on", "test"];
        let command = VmCommand::try_parse_from(args).unwrap();

        let result = command.run(&builder.build()).await;

        assert!(matches!(result, Err(Error::QemuNotFound)));
        let executed = system.get_executed_commands();
        assert_eq!(executed.len(), 1);
        assert!(executed[0].starts_with("qemu-system-x86_64 "));
        assert!(executed[0].contains("-accel tcg"));
        assert!(executed[0].contains("-sandbox on"));
        assert!(executed[0].contains(&format!("path={}", monitor.display())));
        assert!(executed[0].contains(&format!("path={}", qemu.display())));
    }
}
