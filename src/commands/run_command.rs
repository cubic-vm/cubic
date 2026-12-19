use crate::actions::{DeleteInstanceAction, LoadInstanceAction};
use crate::commands::{self, Command};
use crate::error::Result;
use crate::models::{InstanceName, Target};
use crate::util::ResourceLock;
use clap::{self, ArgAction, Parser};

/// Create and start a VM instance
///
/// This command is a shortcut for the three subcommands `create`, `start` and `sh`.
///
/// Cubic generates a name like grumpy-dragon when the name is left out.
/// The default image is the newest Ubuntu LTS release.
///
/// Examples:
///
///   Run a VM instance:
///   $ cubic run
///
///   Run a VM instance with 8 vCPUs, 10G of RAM, 200G of storage:
///   $ cubic run --cpus 8 --memory 10G --disk 200G -i debian:trixie
///
///   Run a VM instance and forward the instance's HTTP port to the host port 8000:
///   $ cubic run --port 8000:80 -i ubuntu
///
///   Run a VM instance and forward the instance's port 8000 to the same host port:
///   $ cubic run --port 8000 -i ubuntu
///
///   Run a VM instance and forward the instance's DNS port to the host port 5353:
///   $ cubic run --port 5353:53/udp -i ubuntu
///
///   Run a VM instance with multiple port forwarding rules:
///   $ cubic run -p 8000:80 -p 5353:53/udp -i ubuntu:latest
///
///   Run a VM instance and install Vim:
///   $ cubic run -e "sudo apt install -y vim" -i ubuntu
///
///   Run a VM instance without network access:
///   $ cubic run --isolate -i ubuntu
///
///   Run a VM instance and delete it when you exit:
///   $ cubic run --rm -i debian:trixie
///
///   Run a VM instance with a given name:
///   $ cubic run example -i ubuntu
///
///   Every distribution has the tags latest and stable. The tag latest is the
///   newest release and the tag stable is the newest long term release. A plain
///   name is a shortcut for stable, so --image ubuntu gives you the last LTS.
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct RunCommand {
    #[clap(flatten)]
    create_cmd: commands::CreateCommand,
    /// Delete the VM instance when the session ends
    #[clap(long, action = ArgAction::SetTrue)]
    rm: bool,
    #[clap(flatten)]
    accel: commands::AccelArg,
    #[clap(flatten)]
    env_args: commands::EnvArgs,
}

impl RunCommand {
    // Best effort, a failure here must not mask the session result.
    async fn cleanup(&self, context: &commands::Context, name: &InstanceName) {
        let Ok(Some(_lock)) = ResourceLock::try_acquire_instance(context, name.as_str()) else {
            return;
        };
        if let Ok(instance) = LoadInstanceAction::new().run(context, name.as_str()) {
            context.get_vm(&instance).quit().await.ok();
            DeleteInstanceAction::new().run(context, &instance).ok();
        }
    }
}

impl Command for RunCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let (name, image, is_chosen) = self.create_cmd.create(context, self.rm).await?;
        if is_chosen {
            let console = context.get_console();
            console.info(&format!("Using name '{name}' and image {image}"));
        }

        let sh = commands::ShCommand {
            target: Target::from_instance_name(name.clone()),
            accel: self.accel,
            env_args: self.env_args.clone(),
        };
        // Ctrl+C ends the session like an exit. The dropped shell cannot
        // reset the terminal, so reset it here.
        let result = tokio::select! {
            result = sh.run(context) => result,
            _ = tokio::signal::ctrl_c() => {
                context.get_console().set_raw_mode(false);
                Ok(130)
            }
        };

        if self.rm {
            self.cleanup(context, &name).await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::{Environment, Instance};
    use crate::platform::{FileSystem, SystemMock};
    use std::str::FromStr;
    use std::sync::Arc;

    #[tokio::test]
    async fn test_rm_stops_and_deletes_the_instance() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "web".to_string(),
            ..Instance::default()
        }]);
        builder.set_running(&["web"]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        RunCommand::try_parse_from(["run", "--rm", "web", "-i", "debian:trixie"])
            .unwrap()
            .cleanup(&context, &InstanceName::from_str("web").unwrap())
            .await;

        let api = system.get_socket_output(Environment::default().get_api_socket("web"));
        assert!(api.contains(r#""method":"quit""#));
        let dir = Environment::default().get_instance_dir2("web");
        assert!(!system.exists_path(&dir));
    }
}
