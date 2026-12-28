use crate::actions::LoadInstanceAction;
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::models::SnapshotName;
use crate::qcow::QcowReader;
use crate::qemu::QemuImg;
use crate::util::ResourceLock;
use crate::view::Spinner;
use clap::Parser;
use std::sync::Arc;

/// Create a snapshot of a VM instance
///
/// A snapshot saves the disk of a VM instance so it can be restored later with
/// `cubic restore`. You can take one while the VM instance is running. Snapshots
/// share all unchanged data, so keeping several of them takes little extra space.
///
/// The settings of a VM instance, such as vCPUs, memory and forwarded ports, are
/// not part of a snapshot and are never rolled back.
///
/// Examples:
///
///   Snapshot the VM instance 'my-instance' as 'clean':
///   $ cubic snapshot my-instance/clean
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct SnapshotCommand {
    /// Snapshot of a virtual machine instance, written as <INSTANCE>/<SNAPSHOT>
    #[clap(value_name = "INSTANCE/SNAPSHOT")]
    pub snapshot: SnapshotName,
}

impl Command for SnapshotCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let instance_name = self.snapshot.get_instance();

        let _lock = ResourceLock::acquire_instances(context, &[instance_name.as_str()])?;
        let instance = LoadInstanceAction::new().run(context, instance_name.as_str())?;

        let snapshot = self.snapshot.as_str();
        let image = context.get_env().get_instance_image_file(&instance.name);
        let qcow = QcowReader::new().read(context.get_system(), &image)?;
        if qcow.has_snapshot(snapshot) {
            return Err(Error::SnapshotAlreadyExists(
                instance.name.to_string(),
                snapshot.to_string(),
            ));
        }

        let console = context.get_console();
        let text = format!("Creating snapshot {}", self.snapshot);
        let _spinner = Spinner::new(Arc::clone(console), text);
        let vm = context.get_vm(&instance);
        if vm.is_running() {
            vm.create_snapshot(snapshot).await?;
        } else {
            let qemu_img = QemuImg::new(context.get_system());
            qemu_img.create_snapshot(&image, snapshot).await?;
        }

        console.notice(&format!("Created snapshot {}", self.snapshot));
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

    fn build_command(target: &str) -> SnapshotCommand {
        SnapshotCommand {
            snapshot: SnapshotName::from_str(target).unwrap(),
        }
    }

    fn build_context(snapshots: &[&str]) -> (commands::Context, Arc<SystemMock>) {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        builder.add_disk_image("test", 0, 0, snapshots);
        builder.add_snapshot_command("-c", "test", "clean");
        let system = Arc::clone(builder.get_system());
        (builder.build(), system)
    }

    #[tokio::test]
    async fn test_create_snapshot() {
        let (context, system) = build_context(&[]);

        build_command("test/clean").run(&context).await.unwrap();

        assert_eq!(system.get_executed_commands().len(), 1);
    }

    #[tokio::test]
    async fn test_reject_an_existing_snapshot() {
        let (context, system) = build_context(&["clean"]);

        assert!(matches!(
            build_command("test/clean").run(&context).await,
            Err(Error::SnapshotAlreadyExists(instance, snapshot))
                if instance == "test" && snapshot == "clean"
        ));
        assert!(system.get_executed_commands().is_empty());
    }

    #[tokio::test]
    async fn test_create_a_snapshot_of_a_running_instance_through_its_api() {
        let (context, system) = build_context(&[]);
        let socket = context.get_env().get_api_socket("test");
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":1}\n";
        system.insert_socket(&socket, reply);

        build_command("test/clean").run(&context).await.unwrap();

        let requests = system.get_socket_output(&socket);
        assert!(requests.contains(r#""method":"create-snapshot","params":{"name":"clean"}"#));
        assert!(system.get_executed_commands().is_empty());
    }
}
