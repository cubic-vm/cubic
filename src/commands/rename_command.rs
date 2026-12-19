use crate::actions::{ClaimInstanceNameAction, LoadInstanceAction, ModifyInstanceAction};
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::models::InstanceName;
use crate::util::ResourceLock;
use clap::Parser;

/// Rename a VM instance
///
/// Examples:
///
///   Rename the VM instance 'noble' in 'ubuntu':
///   $ cubic rename noble ubuntu
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct RenameCommand {
    /// Name of the virtual machine instance to rename
    old_name: InstanceName,
    /// New name of the virtual machine instance
    new_name: InstanceName,
}

impl Command for RenameCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let names = [self.old_name.as_str(), self.new_name.as_str()];
        let _locks = ResourceLock::acquire_instances(context, &names)?;
        let instance = LoadInstanceAction::new().run(context, self.old_name.as_str())?;
        if context.get_vm(&instance).is_running() {
            return Err(Error::InstanceNotStopped(instance.name.to_string()));
        }

        ClaimInstanceNameAction::new().run(context, self.new_name.as_str())?;
        let env = context.get_env();
        let old_dir = env.get_instance_dir2(&instance.name);
        let new_dir = env.get_instance_dir2(self.new_name.as_str());
        context.get_system().rename_file(&old_dir, &new_dir)?;

        let mut renamed = LoadInstanceAction::new().run(context, self.new_name.as_str())?;
        ModifyInstanceAction::new().run(context, &mut renamed, |_| {})?;
        let console = context.get_console();
        console.notice(&format!("Renamed {} to {}", self.old_name, self.new_name));
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::Instance;
    use crate::platform::SystemMock;
    use std::str::FromStr;
    use std::sync::Arc;

    #[tokio::test]
    async fn test_rename_rewrites_the_ssh_config_for_the_new_name() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "old".to_string(),
            ..Instance::default()
        }]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        RenameCommand {
            old_name: InstanceName::from_str("old").unwrap(),
            new_name: InstanceName::from_str("new").unwrap(),
        }
        .run(&context)
        .await
        .unwrap();

        let path = context.get_env().get_ssh_config_file("new");
        let config = context.get_system().read_file_to_string(&path).unwrap();
        assert!(config.starts_with("Host new new.cubic\n"));
        assert_eq!(system.get_output(), "Renamed old to new\n");
    }
}
