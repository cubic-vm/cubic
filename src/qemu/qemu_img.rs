use crate::error::{Error, Result};
use crate::platform::System;
use crate::qemu::QemuPathBuilder;
use crate::util::SystemCommand;
use std::path::Path;
use std::process::Command;

pub struct QemuImg<'a> {
    system: &'a dyn System,
}

impl<'a> QemuImg<'a> {
    pub fn new(system: &'a dyn System) -> Self {
        Self { system }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new("qemu-img");
        cmd.env("PATH", QemuPathBuilder::new(self.system).build());
        cmd
    }

    fn map_error(error: Error) -> Error {
        match error {
            Error::SystemCommandNotFound(_) => Error::QemuNotFound,
            other => other,
        }
    }

    async fn run(&self, command: Command) -> Result<Vec<u8>> {
        SystemCommand::new(command)
            .run(self.system, None, None)
            .await
            .map_err(Self::map_error)
    }

    pub async fn create_overlay(&self, base_image: &Path, image: &Path) -> Result<()> {
        let mut command = self.command();
        command
            .arg("create")
            .arg("-q")
            .arg("-f")
            .arg("qcow2")
            .arg("-F")
            .arg("qcow2")
            .arg("-b")
            .arg(base_image)
            .arg(image);

        self.run(command).await.map(|_| ())
    }

    pub async fn resize(&self, image: &Path, size: u64) -> Result<()> {
        let mut command = self.command();
        command.arg("resize").arg(image).arg(size.to_string());

        self.run(command).await.map(|_| ())
    }

    pub async fn create_snapshot(&self, image: &Path, name: &str) -> Result<()> {
        self.run_snapshot_command(image, name, "-c").await
    }

    pub async fn restore_snapshot(&self, image: &Path, name: &str) -> Result<()> {
        self.run_snapshot_command(image, name, "-a").await
    }

    pub async fn delete_snapshot(&self, image: &Path, name: &str) -> Result<()> {
        self.run_snapshot_command(image, name, "-d").await
    }

    async fn run_snapshot_command(&self, image: &Path, name: &str, action: &str) -> Result<()> {
        let mut command = self.command();
        command.arg("snapshot").arg(action).arg(name).arg(image);

        self.run(command).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::SystemMock;

    #[tokio::test]
    async fn test_resize_reports_a_missing_qemu() {
        let system = SystemMock::new();

        assert!(matches!(
            QemuImg::new(&system)
                .resize(Path::new("/data/machines/test/image"), 2048)
                .await,
            Err(Error::QemuNotFound)
        ));
    }

    #[tokio::test]
    async fn test_create_overlay_backs_the_image_by_the_base_image() {
        let command = "qemu-img create -q -f qcow2 -F qcow2 -b /cache/images/debian /data/machines/test/machine.img";
        let system = SystemMock::new().add_command_output(command, b"");

        QemuImg::new(&system)
            .create_overlay(
                Path::new("/cache/images/debian"),
                Path::new("/data/machines/test/machine.img"),
            )
            .await
            .unwrap();

        assert_eq!(system.get_executed_commands(), vec![command]);
    }

    #[tokio::test]
    async fn test_resize_passes_the_size_to_qemu_img() {
        let system = SystemMock::new()
            .add_command_output("qemu-img resize /data/machines/test/image 2048", b"");

        QemuImg::new(&system)
            .resize(Path::new("/data/machines/test/image"), 2048)
            .await
            .unwrap();

        assert_eq!(
            system.get_executed_commands(),
            vec!["qemu-img resize /data/machines/test/image 2048"]
        );
    }

    #[tokio::test]
    async fn test_snapshot_commands_pass_the_flag_and_name_to_qemu_img() {
        let image = "/data/machines/test/machine.img";
        let system = SystemMock::new()
            .add_command_output(&format!("qemu-img snapshot -c clean {image}"), b"")
            .add_command_output(&format!("qemu-img snapshot -a clean {image}"), b"")
            .add_command_output(&format!("qemu-img snapshot -d clean {image}"), b"");
        let qemu_img = QemuImg::new(&system);

        qemu_img
            .create_snapshot(Path::new(image), "clean")
            .await
            .unwrap();
        qemu_img
            .restore_snapshot(Path::new(image), "clean")
            .await
            .unwrap();
        qemu_img
            .delete_snapshot(Path::new(image), "clean")
            .await
            .unwrap();

        assert_eq!(
            system.get_executed_commands(),
            vec![
                format!("qemu-img snapshot -c clean {image}"),
                format!("qemu-img snapshot -a clean {image}"),
                format!("qemu-img snapshot -d clean {image}"),
            ]
        );
    }

    #[test]
    fn test_map_error_translates_not_found() {
        assert!(matches!(
            QemuImg::map_error(Error::SystemCommandNotFound("qemu-img".to_string())),
            Error::QemuNotFound
        ));
    }

    #[test]
    fn test_map_error_passes_other_errors_through() {
        assert!(matches!(
            QemuImg::map_error(Error::SystemCommandFailed(
                "cmd".to_string(),
                "cmd".to_string(),
                "boom".to_string()
            )),
            Error::SystemCommandFailed(..)
        ));
    }
}
