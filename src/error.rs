use crate::models::Arch;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

/// Names the operation so every file system implementation words it the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsOperation {
    CreateDir,
    ReadMetadata,
    RemoveDir,
    ReadDir,
    CreateFile,
    OpenFile,
    ReadFile,
    WriteFile,
    RemoveFile,
    LockFile,
    CreateSocket,
}

impl fmt::Display for FsOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}",
            match self {
                FsOperation::CreateDir => "create directory",
                FsOperation::ReadMetadata => "read metadata of",
                FsOperation::RemoveDir => "delete directory",
                FsOperation::ReadDir => "read directory",
                FsOperation::CreateFile => "create file",
                FsOperation::OpenFile => "open file",
                FsOperation::ReadFile => "read file",
                FsOperation::WriteFile => "write file",
                FsOperation::RemoveFile => "delete file",
                FsOperation::LockFile => "lock file",
                FsOperation::CreateSocket => "create socket",
            }
        )
    }
}

#[derive(Error, Debug)]
pub enum Error {
    // Instances
    #[error("VM instance '{0}' does not exist. Run `cubic instances` to list them.")]
    InstanceNotFound(String),

    #[error("Cannot load config of VM instance '{name}' ({}).\n\n{source}", path.display())]
    LoadInstanceConfigFailed {
        name: String,
        path: PathBuf,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    #[error("No VM instance name was given.\n\nProvide at least one VM instance name.")]
    MissingInstanceName,

    // Templates
    #[error("The template is invalid.\n\n{0}")]
    InvalidTemplate(String),

    #[error("The template has no version.\n\nAdd a version to the template: `version = 1`")]
    MissingTemplateVersion,

    #[error(
        "Template version '{0}' is not supported by this version of cubic.\n\nUpgrade cubic or use a supported template version (1)."
    )]
    UnsupportedTemplateVersion(u32),

    #[error(
        "VM instance name '{0}' is already taken.\n\nOptions:\n  - Choose a different name\n  - Connect to the existing VM instance: `cubic sh {0}`"
    )]
    InstanceAlreadyExists(String),

    #[error(
        "VM instance '{0}' must be stopped to proceed.\n\nRun `cubic stop --wait {0}` to stop it now."
    )]
    InstanceNotStopped(String),

    #[error("VM instance '{0}' is not running")]
    InstanceNotRunning(String),

    #[error("VM instance '{0}' needs a restart for this feature. Run `cubic restart {0}`.")]
    InstanceNeedsRestart(String),

    #[error("Request to VM instance '{0}' failed ({1})")]
    VmRequestFailed(String, String),

    #[error("VM instance '{0}' sent an invalid reply ({1})")]
    VmInvalidReply(String, String),

    #[error("VM instance '{0}' did not respond in time")]
    VmRequestTimeout(String),

    #[error(
        "Timed out waiting for the console of VM instance '{0}'.\n\nTroubleshoot:\n  - Check that the VM instance is running: `cubic instances`\n  - Run with --verbose to see the QEMU command\n  - Try again, the system may be under load"
    )]
    ConsoleTimeout(String),

    #[error(
        "Not enough free CPUs or memory to start VM instance '{0}'.\n\nTroubleshoot:\n  - Free up resources by stopping other VM instances or processes\n  - Reduce the VM instance size: `cubic modify {0} --cpus <n> --memory <size>`\n  - Accept the proposed smaller size by running with --yes"
    )]
    NotEnoughHostResources(String),

    #[error("Cannot shrink the disk of VM instance '{0}'. Disks can only grow.")]
    CannotShrinkDisk(String),

    #[error(
        "Snapshot '{0}' does not exist. Run `cubic show {instance}` to list them.",
        instance = .0.split('/').next().unwrap_or_default()
    )]
    SnapshotNotFound(String),

    #[error(
        "Cannot show snapshot '{0}'. Run `cubic show {instance}` to see its snapshots.",
        instance = .0.split('/').next().unwrap_or_default()
    )]
    CannotShowSnapshot(String),

    #[error("VM instance '{0}' already has a snapshot '{1}'")]
    SnapshotAlreadyExists(String, String),

    #[error(
        "Hardware acceleration needs a guest arch equal to the host arch.\n\nVM instance '{0}' is {1} and this host is {2}.\n\nRun it with `--accel off` to use software emulation."
    )]
    ArchMismatch(String, Arch, Arch),

    #[error("Disk image '{}' is not a valid qcow2 image", .0.display())]
    InvalidDiskImage(PathBuf),

    // Images
    #[error("Image '{0}' does not exist. Run `cubic images` to list them.")]
    ImageNotFound(String),

    #[error("Image '{0}' is not cached. Run `cubic images` to see which are.")]
    ImageNotCached(String),

    #[error("No checksum found for image '{0}'.\n\nChecksum file: {1}")]
    ChecksumNotFound(String, String),

    #[error("Checksum of image '{0}' does not match.\n\nThe download may be corrupt. Try again.")]
    ChecksumMismatch(String),

    #[error("No image found in '{0}'")]
    NoImageFound(String),

    #[error("Provider '{0}' returned no image. Refusing to write an incomplete image list.")]
    EmptyImageProvider(String),

    // QEMU and system commands
    #[error("{}", format_qemu_not_found_help())]
    QemuNotFound,

    #[error("Failed to start VM instance '{0}'. Run `cubic log {0}` for details.")]
    StartFailed(String),

    #[error("System command '{0}' was not found on PATH")]
    SystemCommandNotFound(String),

    // Holds the program, the full command line and the reason
    #[error("'{0}' failed\n\n{reason}", reason = .2.trim())]
    SystemCommandFailed(String, String, String),

    #[error("'{0}' did not finish in time")]
    SystemCommandTimeout(String),

    #[error("Cannot change port forward rule {1} on VM instance '{0}' ({2})")]
    PortForwardFailed(String, String, String),

    #[error("Cannot detect your shell. Name it instead, for example `cubic completions bash`.")]
    CouldNotDetectShell,

    #[error("An interactive terminal is required to answer the prompt")]
    TerminalRequired,

    #[error("An interactive terminal is required to confirm. Use --yes to answer it in advance.")]
    ConfirmRequired,

    #[cfg(unix)]
    #[error("Environment variable '{0}' is not set.\n\nSet it with `export {0}=<path>`.")]
    UnsetEnvVar(String),

    #[cfg(windows)]
    #[error("Environment variable '{0}' is not set.\n\nSet it with `$env:{0} = \"<path>\"`.")]
    UnsetEnvVar(String),

    // File system
    #[error("Cannot {operation} '{}' ({source})", path.display())]
    FileSystem {
        operation: FsOperation,
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("Cannot rename file from '{}' to '{}' ({source})", from.display(), to.display())]
    RenameFile {
        from: PathBuf,
        to: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("Cannot copy file from '{}' to '{}' ({source})", from.display(), to.display())]
    CopyFile {
        from: PathBuf,
        to: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("Cannot copy '{0}' onto or into itself")]
    CopyOntoItself(String),

    #[error("Invalid path: {0}")]
    InvalidPath(String),

    // Fallback. Anything that knows a path or a port reports that instead.
    #[error("(io) {0}")]
    Io(#[from] io::Error),

    // Network and SSH
    #[error("Cannot connect to port {0} ({1})")]
    ConnectionFailed(u16, #[source] io::Error),

    #[error("Cannot reserve a free local port for SSH ({0})")]
    PortReservationFailed(#[source] io::Error),

    #[error("Cannot connect to VM instance '{0}' ({1})\n\nSee `cubic log {0}` for details.")]
    SshConnectionFailed(String, String),

    #[error("VM instance '{0}' is not ready for SSH yet")]
    SshPortNotReady(String),

    #[error("Lost the connection to VM instance '{0}'.\n\nSee `cubic log {0}` for details.")]
    SshConnectionLost(String),

    #[error("Authentication on VM instance '{0}' was cancelled")]
    SshAuthCancelled(String),

    #[error("The new SSH host key of VM instance '{0}' was not trusted")]
    SshHostKeyRejected(String),

    #[error("Cannot read SSH key '{path}' ({1})", path = .0.display())]
    ReadSshKey(PathBuf, #[source] russh::keys::ssh_key::Error),

    #[error("Cannot generate SSH key '{path}' ({1})", path = .0.display())]
    GenerateSshKey(PathBuf, #[source] russh::keys::ssh_key::Error),

    #[error("(ssh) {0}")]
    Ssh(#[from] russh::keys::ssh_key::Error),

    #[error("Cannot {operation} '{path}' on the VM instance ({source})")]
    Sftp {
        operation: FsOperation,
        path: String,
        #[source]
        source: russh_sftp::client::error::Error,
    },

    #[error("Cannot open an SFTP session on VM instance '{instance}' ({source})")]
    SftpSession {
        instance: String,
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    #[error("(web) {0}")]
    Web(#[source] reqwest::Error),

    #[error(
        "The server did not respond in time. Check your network and try again. If your network uses a proxy, set HTTPS_PROXY."
    )]
    WebTimeout,

    #[error(
        "Could not connect to the server. Check your network and try again. If your network uses a proxy, set HTTPS_PROXY."
    )]
    WebConnect,

    // Parsing
    #[error("Arch '{0}' is not supported. Choose a supported arch: 'x86-64' or 'aarch64'.")]
    UnknownArch(String),

    #[error(
        "Username must start with a letter or underscore and contain only letters, digits, underscores and dashes."
    )]
    InvalidUsername(String),

    // Serialization
    #[error("(json) {0}")]
    SerdeJson(#[from] serde_json::Error),

    #[error("(toml) {0}")]
    SerdeToml(#[from] toml::ser::Error),
}

impl Error {
    pub fn from_fs(operation: FsOperation, path: &Path, source: io::Error) -> Self {
        Error::FileSystem {
            operation,
            path: path.to_path_buf(),
            source,
        }
    }

    pub fn from_sftp(
        operation: FsOperation,
        path: &str,
        source: russh_sftp::client::error::Error,
    ) -> Self {
        Error::Sftp {
            operation,
            path: path.to_string(),
            source,
        }
    }

    pub fn from_config(
        name: &str,
        path: &Path,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Error::LoadInstanceConfigFailed {
            name: name.to_string(),
            path: path.to_path_buf(),
            source: Box::new(source),
        }
    }

    pub fn from_sftp_session(
        instance: &str,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Error::SftpSession {
            instance: instance.to_string(),
            source: Box::new(source),
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Error::WebTimeout
        } else if error.is_connect() {
            Error::WebConnect
        } else {
            Error::Web(error)
        }
    }
}

fn format_qemu_not_found_help() -> String {
    let install = if cfg!(target_os = "macos") {
        "  - brew install qemu"
    } else if cfg!(target_os = "windows") {
        "  - winget install SoftwareFreedomConservancy.QEMU
  - or download QEMU from https://www.qemu.org/download/#windows"
    } else {
        "  - Debian/Ubuntu:  sudo apt install qemu-system qemu-utils ovmf qemu-efi-aarch64
  - Fedora/RHEL:    sudo dnf install qemu-system-x86 qemu-img edk2-ovmf edk2-aarch64
  - Arch Linux:     sudo pacman -S qemu-full edk2-ovmf edk2-armvirt
  - openSUSE:       sudo zypper install qemu qemu-tools qemu-ovmf-x86_64 qemu-uefi-aarch64"
    };
    format!(
        "QEMU or its UEFI firmware was not found.

Cubic needs the following to run virtual machines:
  - qemu-system-x86_64  (x86-64 VMs)
  - qemu-system-aarch64 (aarch64 VMs)
  - qemu-img            (disk image management)
  - UEFI firmware

Install QEMU and its UEFI firmware:
{install}

Or set CUBIC_QEMU_DIR to the directory that contains your QEMU install
(CUBIC_QEMU_FW_AMD64 / CUBIC_QEMU_FW_ARM64 override just the UEFI firmware path)."
    )
}
