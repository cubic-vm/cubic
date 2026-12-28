use crate::actions::{DeleteInstanceAction, LoadInstanceAction};
use crate::commands::{self, Command};
use crate::error::{Error, Result};
use crate::image::{ImageFactory, ImageStore};
use crate::models::{ImageName, InstanceName, ResourceName};
use crate::qcow::QcowReader;
use crate::qemu::QemuImg;
use crate::util::ResourceLock;
use crate::view::ConfirmDialog;
use clap::Parser;
use std::collections::HashSet;

/// Delete VM instances, snapshots and images
///
/// A target written as <INSTANCE> deletes the whole VM instance including all
/// of its snapshots. A target written as <INSTANCE>/<SNAPSHOT> deletes only
/// that one snapshot and leaves the VM instance alone. A target written as
/// <DISTRO>:<TAG> deletes the cached VM image file.
///
/// Examples:
///
///   Delete the VM instance 'my-instance':
///   $ cubic delete my-instance
///
///   Delete multiple VM instances:
///   $ cubic delete trixie noble
///
///   Delete the snapshot 'clean' of the VM instance 'my-instance':
///   $ cubic delete my-instance/clean
///
///   Delete the cached VM image of the latest Ubuntu release:
///   $ cubic delete ubuntu:latest
///
///   Delete multiple VM instances without confirmation:
///   $ cubic delete --yes trixie noble
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct DeleteCommand {
    /// Delete the VM instances even when running (Deprecated)
    #[clap(hide = true, short, long, default_value_t = false)]
    force: bool,
    #[clap(flatten)]
    yes: commands::YesArg,
    /// Names of the virtual machine instances, their snapshots or images
    #[clap(value_name = "TARGETS", required = true)]
    targets: Vec<ResourceName>,
}

impl DeleteCommand {
    /// The targets to act on. A snapshot whose instance is deleted as a whole is
    /// dropped, because deleting the instance already removes its snapshots.
    /// Duplicates are dropped so a target is never deleted twice.
    fn get_targets(&self) -> Vec<&ResourceName> {
        let deleted_instances: HashSet<&InstanceName> = self
            .targets
            .iter()
            .filter_map(|target| match target {
                ResourceName::Instance(instance) => Some(instance),
                _ => None,
            })
            .collect();

        let mut seen = HashSet::new();
        self.targets
            .iter()
            .filter(|target| match target {
                ResourceName::Snapshot(snapshot) => {
                    !deleted_instances.contains(snapshot.get_instance())
                }
                _ => true,
            })
            .filter(|target| seen.insert(target.to_string()))
            .collect()
    }

    async fn delete_target(context: &commands::Context, target: &ResourceName) -> Result<()> {
        let instance_name = match target {
            ResourceName::Instance(instance) => instance,
            ResourceName::Snapshot(snapshot) => snapshot.get_instance(),
            ResourceName::Image(name) => return Self::delete_image(context, name),
        };
        let _lock = ResourceLock::acquire_instances(context, &[instance_name.as_str()])?;

        let instance = LoadInstanceAction::new().run(context, instance_name.as_str())?;
        match target {
            ResourceName::Snapshot(snapshot_name) => {
                let vm = context.get_vm(&instance);
                if vm.is_running() {
                    return vm.delete_snapshot(snapshot_name.as_str()).await;
                }
                let image = context.get_env().get_instance_image_file(&instance.name);
                let qemu_img = QemuImg::new(context.get_system());
                qemu_img
                    .delete_snapshot(&image, snapshot_name.as_str())
                    .await
            }
            _ => {
                let command = commands::StopCommand {
                    all: false.into(),
                    wait: true,
                    kill: true,
                    instances: vec![instance_name.clone()].into(),
                };
                command.stop(context).await?;
                DeleteInstanceAction::new().run(context, &instance)
            }
        }
    }

    fn check_image(context: &commands::Context, name: &ImageName) -> Result<()> {
        let image = ImageFactory::find_image(name)?;
        if !ImageStore::new().exists(context.get_system(), context.get_env(), &image) {
            return Err(Error::ImageNotCached(name.to_string()));
        }
        Ok(())
    }

    fn delete_image(context: &commands::Context, name: &ImageName) -> Result<()> {
        let image = ImageFactory::find_image(name)?;
        let _lock = ResourceLock::acquire_image(context, &image)?;
        // Two tags such as ubuntu:latest and ubuntu:resolute share one file
        let file = context.get_env().get_image_file(&image.to_file_name());
        if context.get_system().exists_path(&file) {
            context.get_system().remove_file(&file)?;
        }
        Ok(())
    }
}

impl Command for DeleteCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let console = context.get_console();

        for target in &self.targets {
            let instance_name = match target {
                ResourceName::Instance(instance) => instance,
                ResourceName::Snapshot(snapshot) => snapshot.get_instance(),
                ResourceName::Image(name) => {
                    Self::check_image(context, name)?;
                    continue;
                }
            };
            if !context.has_instance(instance_name.as_str()) {
                return Err(Error::InstanceNotFound(instance_name.to_string()));
            }

            if let ResourceName::Snapshot(snapshot_name) = target {
                let env = context.get_env();
                let image = env.get_instance_image_file(instance_name.as_str());
                let qcow = QcowReader::new().read(context.get_system(), &image)?;
                if !qcow.has_snapshot(snapshot_name.as_str()) {
                    return Err(Error::SnapshotNotFound(target.to_string()));
                }
            }
        }

        let targets = self.get_targets();

        let is_instance = |target: &&ResourceName| matches!(target, ResourceName::Instance(_));
        let question = if targets.iter().any(is_instance) {
            "Running instances are stopped before deletion.\nDo you want to proceed?"
        } else {
            "Do you want to proceed?"
        };
        if !self.yes.value && !ConfirmDialog::new(question).confirm(console)? {
            return Ok(0);
        }

        let mut deleted = Vec::new();
        let mut failed = false;
        for target in &targets {
            match Self::delete_target(context, target).await {
                Ok(()) => deleted.push(target.to_string()),
                Err(error) => {
                    console.error(&format!("Failed to delete {target}: {error}"));
                    failed = true;
                }
            }
        }

        if !deleted.is_empty() {
            console.notice(&format!("Deleted {}", deleted.join(", ")));
        }
        Ok(failed.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::{Environment, Instance};
    use crate::platform::{FileSystem, SystemMock};
    use std::sync::Arc;

    struct Recorders {
        system: Arc<SystemMock>,
        // The qemu-img call that deletes test/clean
        delete_clean: String,
    }

    impl Recorders {
        fn has_instance(&self) -> bool {
            let dir = Environment::default().get_instance_dir2("test");
            self.system.exists_path(&dir)
        }

        fn count_snapshot_deletes(&self) -> usize {
            let commands = self.system.get_executed_commands();
            commands.iter().filter(|c| **c == self.delete_clean).count()
        }
    }

    // Builds a context with the instance "test" whose image holds `snapshots`
    fn build_context(snapshots: &[&str]) -> (commands::Context, Recorders) {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        builder.add_disk_image("test", 0, 0, snapshots);
        let recorders = Recorders {
            system: Arc::clone(builder.get_system()),
            delete_clean: builder.add_snapshot_command("-d", "test", "clean"),
        };
        (builder.build(), recorders)
    }

    fn build_command(targets: &[&str]) -> DeleteCommand {
        DeleteCommand {
            force: false,
            yes: commands::YesArg { value: true },
            targets: targets
                .iter()
                .map(|target| target.parse().unwrap())
                .collect(),
        }
    }

    #[tokio::test]
    async fn test_delete_instance() {
        let (context, recorders) = build_context(&["clean"]);

        build_command(&["test"]).run(&context).await.unwrap();

        assert!(!recorders.has_instance());
        assert_eq!(recorders.count_snapshot_deletes(), 0);
    }

    #[tokio::test]
    async fn test_delete_snapshot_keeps_the_instance() {
        let (context, recorders) = build_context(&["clean"]);

        build_command(&["test/clean"]).run(&context).await.unwrap();

        assert_eq!(recorders.count_snapshot_deletes(), 1);
        assert!(recorders.has_instance());
    }

    #[tokio::test]
    async fn test_delete_snapshot_of_a_running_instance_keeps_it_running() {
        let (context, recorders) = build_context(&["clean"]);
        let socket = context.get_env().get_api_socket("test");
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":1}\n";
        recorders.system.insert_socket(&socket, reply);

        build_command(&["test/clean"]).run(&context).await.unwrap();

        let requests = recorders.system.get_socket_output(&socket);
        assert!(requests.contains(r#""method":"delete-snapshot","params":{"name":"clean"}"#));
        assert!(!requests.contains(r#""method":"stop""#));
        assert_eq!(recorders.count_snapshot_deletes(), 0);
    }

    #[tokio::test]
    async fn test_delete_ignores_duplicate_targets() {
        let (context, recorders) = build_context(&["clean"]);

        build_command(&["test/clean", "test/clean"])
            .run(&context)
            .await
            .unwrap();

        assert_eq!(recorders.count_snapshot_deletes(), 1);
    }

    #[tokio::test]
    async fn test_delete_instance_skips_its_own_snapshot() {
        let (context, recorders) = build_context(&["clean"]);

        build_command(&["test/clean", "test"])
            .run(&context)
            .await
            .unwrap();

        assert!(!recorders.has_instance());
        assert_eq!(recorders.count_snapshot_deletes(), 0);
    }

    #[tokio::test]
    async fn test_delete_continues_after_a_failed_target() {
        // Deleting test/deps fails because qemu-img has no recorded answer for it
        let (context, recorders) = build_context(&["deps", "clean"]);

        let command = build_command(&["test/deps", "test/clean"]);

        assert!(matches!(command.run(&context).await, Ok(1)));
        assert_eq!(recorders.count_snapshot_deletes(), 1);
        let output = recorders.system.get_output();
        assert!(output.ends_with("Deleted test/clean\n"));
    }

    #[tokio::test]
    async fn test_reject_an_unknown_snapshot() {
        let (context, recorders) = build_context(&["deps"]);

        assert!(matches!(
            build_command(&["test/clean"]).run(&context).await,
            Err(Error::SnapshotNotFound(name)) if name == "test/clean"
        ));
        assert!(recorders.has_instance());
    }

    #[tokio::test]
    async fn test_delete_image_removes_the_cached_file() {
        let file = Environment::default().get_image_file("debian_bookworm_amd64");
        let builder = ContextBuilder::new(SystemMock::new().add_file(&file, b"image"));
        let system = Arc::clone(builder.get_system());

        build_command(&["debian:bookworm:amd64"])
            .run(&builder.build())
            .await
            .unwrap();

        assert!(!system.exists_path(&file));
    }

    #[tokio::test]
    async fn test_reject_an_uncached_image() {
        let (context, _) = build_context(&[]);
        let image: ImageName = "debian:bookworm:amd64".parse().unwrap();

        assert!(matches!(
            build_command(&["debian:bookworm:amd64"]).run(&context).await,
            Err(Error::ImageNotCached(name)) if name == image.to_string()
        ));
    }
}
