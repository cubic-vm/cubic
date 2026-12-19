use crate::commands::{self, Command};
use crate::error::Result;
use clap::Parser;

/// Restart VM instances
///
/// Examples:
///
///   Restart the VM instance 'my-instance':
///   $ cubic restart my-instance
///
///   Restart multiple VM instances:
///   $ cubic restart trixie noble
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct RestartCommand {
    #[clap(flatten)]
    pub accel: commands::AccelArg,
    #[clap(flatten)]
    instances: commands::InstancesArg,
}

impl Command for RestartCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        commands::StopCommand {
            all: false.into(),
            wait: true,
            kill: false,
            instances: self.instances.value.clone().into(),
        }
        .stop(context)
        .await?;
        let names = commands::StartCommand {
            qemu_args: None,
            accel: self.accel,
            wait: true,
            yes: commands::YesArg { value: false },
            instances: self.instances.value.clone().into(),
        }
        .start(context)
        .await?;
        if !names.is_empty() {
            let names = names.join(", ");
            context.get_console().notice(&format!("Restarted {names}"));
        }
        Ok(0)
    }
}
