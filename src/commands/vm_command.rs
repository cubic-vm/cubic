use crate::actions::{LoadInstanceAction, ModifyInstanceAction, StartInstanceAction};
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::models::Instance;
use crate::ssh::SshClient;
use crate::vm::VmServer;
use clap::Parser;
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
        console.info(&format!("Starting VM instance '{name}'"));
        let instance = LoadInstanceAction::new().run(context, name)?;
        let server = VmServer::bind(context, &instance)?;
        let mut action = StartInstanceAction::new(&instance);
        tokio::select! {
            result = action.run(context, &self.qemu_args, self.accel.value) => result.map(|_| 0),
            never = server.run() => match never {},
            never = self.wait_for_login(context, &instance, &server) => match never {},
        }
    }
}

impl VmCommand {
    async fn wait_for_login(
        &self,
        context: &commands::Context,
        instance: &Instance,
        server: &VmServer<'_>,
    ) -> Infallible {
        let console = context.get_console();
        let first_boot = instance.first_boot;
        let mut instance = instance.clone();
        let ssh = SshClient::new(context);

        let mut result = loop {
            match ssh.try_login(&mut instance).await {
                Ok(false) if first_boot => {}
                Ok(_) => break Ok(()),
                Err(Error::SshConnectionFailed(_)) => {}
                Err(error) => break Err(error),
            }
            tokio::time::sleep(LOGIN_RETRY_DELAY).await;
        };
        if result.is_ok() && first_boot {
            result = ModifyInstanceAction::new().run(context, &mut instance, |instance| {
                instance.first_boot = false;
            });
        }
        if let Err(error) = result {
            console.error(&error.to_string());
        }
        server.set_running();
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::error::Error;
    use crate::models::{Arch, Instance};
    use crate::platform::SystemMock;
    use std::sync::Arc;

    #[tokio::test]
    async fn test_runs_qemu_for_the_instance() {
        let system = SystemMock::new().add_env_var("CUBIC_QEMU_FW_AMD64", "/fw/OVMF.fd");
        let builder = ContextBuilder::new(system);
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
    }
}
