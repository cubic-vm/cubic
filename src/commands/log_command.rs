use crate::actions::LoadInstanceAction;
use crate::commands::{self, Command};
use crate::error::{Error, FsOperation, Result};
use clap::Parser;
use std::io::{BufRead, BufReader};

/// Show the log of a VM instance
///
/// Examples:
///
///   Show the log of the VM instance 'my-instance'
///   $ cubic log my-instance
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct LogCommand {
    #[clap(flatten)]
    instance: commands::InstanceArg,
}

impl Command for LogCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let instance = LoadInstanceAction::new().run(context, self.instance.value.as_str())?;
        let path = context.get_env().get_log_file(&instance.name);
        let system = context.get_system();
        if !system.exists_path(&path) {
            return Ok(0);
        }

        let console = context.get_console();
        let log = BufReader::new(system.open_file(&path)?);
        for line in log.split(b'\n') {
            let line = line.map_err(|e| Error::from_fs(FsOperation::ReadFile, &path, e))?;
            console.print(&String::from_utf8_lossy(&line));
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::Instance;
    use crate::platform::{Access, FileSystem, SystemMock};
    use std::sync::Arc;

    fn build_context(log: Option<&[u8]>) -> (commands::Context, Arc<SystemMock>) {
        let mut builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        let path = builder.get_env().get_log_file("test");
        let system = Arc::clone(builder.get_system());
        if let Some(log) = log {
            system.write_file(&path, log, Access::Normal).unwrap();
        }
        (builder.build(), system)
    }

    #[tokio::test]
    async fn test_prints_the_log_of_the_instance() {
        let (context, system) = build_context(Some(b"debug: launched\nerror: QEMU failed\n"));
        let command = LogCommand::try_parse_from(["log", "test"]).unwrap();

        command.run(&context).await.unwrap();

        assert_eq!(system.get_output(), "debug: launched\nerror: QEMU failed\n");
    }

    #[tokio::test]
    async fn test_prints_nothing_for_an_instance_that_never_started() {
        let (context, system) = build_context(None);
        let command = LogCommand::try_parse_from(["log", "test"]).unwrap();

        command.run(&context).await.unwrap();

        assert_eq!(system.get_output(), "");
    }
}
