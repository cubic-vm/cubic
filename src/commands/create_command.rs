use crate::actions::{ClaimInstanceNameAction, CreateInstanceAction};
use crate::commands::{Command, Context};
use crate::error::Result;
use crate::image::{ImageFactory, ImageFetcher};
use crate::models::{
    DataSize, Environment, Image, ImageName, Instance, InstanceName, InstanceNameGenerator,
    LOW_DISK_SPACE_WARNING, PortForward, ResourceAllocator, Template, UserName,
};
use crate::platform::System;
use crate::util::ResourceLock;
use crate::view::Spinner;
use clap::{ArgAction, Parser};
use std::path::Path;
use std::sync::Arc;

/// The disk size of a new VM instance, 100 GiB.
pub const DEFAULT_DISK_SIZE: DataSize = DataSize::new(100 * 1024_usize.pow(3));

/// The image of a new VM instance, the newest Ubuntu LTS.
pub const DEFAULT_IMAGE: &str = "ubuntu";

/// Create a VM instance
///
/// This command only creates the VM instance. Use cubic start <instance> to power
/// it on and cubic sh <instance> to connect to it.
///
/// Cubic generates a name like grumpy-dragon when the name is left out.
/// The default image is the newest Ubuntu LTS release.
///
/// Examples:
///
///   Create a VM instance:
///   $ cubic create
///
///   Create a VM instance with 8 vCPUs, 10G of RAM, 200G of storage:
///   $ cubic create --cpus 8 --memory 10G --disk 200G -i debian:trixie
///
///   Create a VM instance and forward the instance's HTTP port to the host port 8000:
///   $ cubic create --port 8000:80 -i ubuntu
///
///   Create a VM instance and forward the instance's port 8000 to the same host port:
///   $ cubic create --port 8000 -i ubuntu
///
///   Create a VM instance and forward the instance's DNS port to the host port 5353:
///   $ cubic create --port 5353:53/udp -i ubuntu
///
///   Create a VM instance with multiple port forwarding rules:
///   $ cubic create -p 8000:80 -p 5353:53/udp -i ubuntu:latest
///
///   Create a VM instance and install Vim:
///   $ cubic create -e "sudo apt install -y vim" -i ubuntu
///
///   Create a VM instance without network access:
///   $ cubic create --isolate -i ubuntu
///
///   Create a VM instance from a VM template (command line arguments override the VM template):
///   $ cubic create --template ./my-template.toml
///
///   Create a VM instance with network access from a VM template that isolates it:
///   $ cubic create --template ./my-template.toml --no-isolate
///
///   Create a VM instance with a given name:
///   $ cubic create example -i ubuntu
///
///   Every distribution has the tags latest and stable. The tag latest is the
///   newest release and the tag stable is the newest long term release. A plain
///   name is a shortcut for stable, so --image ubuntu gives you the last LTS.
///
#[derive(Parser)]
#[clap(verbatim_doc_comment)]
pub struct CreateCommand {
    /// Name of the virtual machine instance
    #[clap(id = "instance", value_name = "INSTANCE")]
    pub instance_name: Option<InstanceName>,
    /// VM template file with default values (e.g. --template ./my-template.toml)
    #[clap(short, long)]
    template: Option<String>,
    /// VM image name (e.g. 'debian:trixie', 'debian:latest' or 'debian', default: ubuntu)
    #[clap(short, long)]
    image: Option<ImageName>,
    /// Username of the guest account (default: your user name on the host)
    #[clap(short, long)]
    user: Option<UserName>,
    /// Number of vCPUs for the VM instance (default: derived from host resources)
    #[clap(short, long)]
    cpus: Option<u16>,
    /// Memory amount of the VM instance (default: derived from host resources)
    #[clap(alias = "mem", short, long)]
    memory: Option<DataSize>,
    /// Disk size of the VM instance (default: 100G)
    #[clap(short, long)]
    disk: Option<DataSize>,
    /// Forward ports from guest to host (e.g. -p 8000, -p 8000:80 or -p 5353:53/udp)
    #[clap(short, long)]
    port: Vec<PortForward>,
    /// Execute a command once on the first boot (repeatable, e.g. -e "sudo apt install ...")
    #[clap(short, long)]
    execute: Vec<String>,
    /// Isolate the VM instance from network
    #[clap(long, action = ArgAction::SetTrue, conflicts_with = "no_isolate")]
    isolate: bool,
    /// Connect the VM instance to the network, even if the VM template isolates it
    #[clap(long, action = ArgAction::SetTrue)]
    no_isolate: bool,
}

impl CreateCommand {
    /// Reads the template, which provides default values that any command line
    /// argument overrides.
    fn read_template(&self, system: &dyn System) -> Result<Option<Template>> {
        self.template
            .as_deref()
            .map(|path| Template::parse(&system.read_file_to_string(Path::new(path))?))
            .transpose()
    }

    fn resolve_image(&self, template: Option<&Template>) -> Option<ImageName> {
        self.image
            .clone()
            .or_else(|| template.and_then(|t| t.image.clone()))
    }

    fn build_instance(
        &self,
        template: Option<&Template>,
        env: &Environment,
        image: &Image,
        ssh_port: u16,
        default_cpus: u16,
        default_mem: DataSize,
    ) -> Instance {
        // A command list is joined so the commands run in order and stop at the first failure.
        let commands = if self.execute.is_empty() {
            template.map(|t| t.run.clone()).unwrap_or_default()
        } else {
            self.execute.clone()
        };

        Instance {
            arch: image.arch,
            os: Some(image.get_image_name()),
            user: self
                .user
                .clone()
                .or_else(|| template.and_then(|t| t.user.clone()))
                .unwrap_or_else(|| env.get_username().clone())
                .to_ascii_lowercase(),
            cpus: self
                .cpus
                .or_else(|| template.and_then(|t| t.cpus))
                .unwrap_or(default_cpus),
            mem: self
                .memory
                .clone()
                .or_else(|| template.and_then(|t| t.memory.clone()))
                .unwrap_or(default_mem),
            ssh_port,
            hostfwd: if self.port.is_empty() {
                template.map(|t| t.ports.clone()).unwrap_or_default()
            } else {
                self.port.clone()
            },
            execute: (!commands.is_empty()).then(|| commands.join(" && ")),
            isolate: !self.no_isolate
                && (self.isolate || template.and_then(|t| t.isolate).unwrap_or(false)),
            ..Instance::default()
        }
    }
}

impl CreateCommand {
    fn resolve_disk(&self, template: Option<&Template>) -> DataSize {
        self.disk
            .clone()
            .or_else(|| template.and_then(|t| t.disk.clone()))
            .unwrap_or(DEFAULT_DISK_SIZE)
    }

    fn resolve_name(&self, context: &Context) -> InstanceName {
        self.instance_name.clone().unwrap_or_else(|| {
            // The generator is endless, so there is always a name.
            InstanceNameGenerator::new()
                .find(|name| !context.has_instance(name.as_str()))
                .unwrap()
        })
    }

    /// Creates the instance and returns its name and image, and whether cubic
    /// chose either of them for the user.
    pub async fn create(
        &self,
        context: &Context,
        auto_remove: bool,
    ) -> Result<(InstanceName, String, bool)> {
        let console = context.get_console();
        let env = context.get_env();

        let name = self.resolve_name(context);
        let _instance_lock = ResourceLock::acquire_instances(context, &[name.as_str()])?;
        ClaimInstanceNameAction::new().run(context, name.as_str())?;

        if ResourceAllocator::is_disk_space_low(context.get_system(), env) {
            console.warn(LOW_DISK_SPACE_WARNING);
        }

        let template = self.read_template(context.get_system())?;
        let image_name = self.resolve_image(template.as_ref());
        let is_default_image = image_name.is_none();
        let image_name = image_name.unwrap_or_else(|| DEFAULT_IMAGE.parse().unwrap());

        // Fetch image
        let image = &ImageFactory::find_image(&image_name)?;
        let _image_lock = ResourceLock::acquire_image(context, image)?;
        ImageFetcher::new().ensure_cached(context, image).await?;

        let text = format!("Creating {name}");
        let _spinner = Spinner::new(Arc::clone(console), text);
        let ssh_port = context.get_system().bind_port()?;

        let (default_cpus, default_mem) =
            ResourceAllocator::read_from_host(context.get_system()).get_default_resources();

        let mut instance = Instance {
            name: name.to_string(),
            ..self.build_instance(
                template.as_ref(),
                env,
                image,
                ssh_port,
                default_cpus,
                default_mem,
            )
        };

        let mut disk = self.resolve_disk(template.as_ref());
        for warning in ResourceAllocator::enforce_minimums(
            &mut instance.cpus,
            &mut instance.mem,
            Some(&mut disk),
        ) {
            console.warn(&warning);
        }

        console.debug(&format!(
            "Resolved instance '{}': {} vCPUs, {} memory, {} disk, ssh_port={}",
            instance.name,
            instance.cpus,
            instance.mem.to_size(),
            disk.to_size(),
            instance.ssh_port,
        ));

        let image_path = &env.get_image_file(&image.to_file_name());
        CreateInstanceAction::new()
            .run(context, image_path, instance, Some(&disk), auto_remove)
            .await?;

        let is_chosen = self.instance_name.is_none() || is_default_image;
        Ok((name, image.get_image_name(), is_chosen))
    }
}

impl Command for CreateCommand {
    async fn run(&self, context: &Context) -> Result<u8> {
        let (name, image, _) = self.create(context, false).await?;
        let console = context.get_console();
        console.notice(&format!("Created {name} from {image}"));
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::error::Error;
    use crate::models::{Arch, HashAlg};
    use crate::platform::SystemMock;
    use std::path::PathBuf;
    use std::str::FromStr;

    const GIB: usize = 1024_usize.pow(3);

    #[tokio::test]
    async fn test_create_rejects_existing_instance_name() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            ..Instance::default()
        }]);
        let context = builder.build();

        let result = CreateCommand::try_parse_from(["create", "test", "-i", "debian:bookworm"])
            .unwrap()
            .run(&context)
            .await;

        assert!(matches!(
            result,
            Err(Error::InstanceAlreadyExists(ref name)) if name == "test"
        ));
    }

    #[test]
    fn test_resolve_name_keeps_a_given_name_and_generates_a_missing_one() {
        let context = ContextBuilder::new(SystemMock::new()).build();

        let given = CreateCommand::try_parse_from(["create", "web"])
            .unwrap()
            .resolve_name(&context);
        assert_eq!(given.as_str(), "web");

        let generated = CreateCommand::try_parse_from(["create"])
            .unwrap()
            .resolve_name(&context);
        assert_eq!(generated.as_str().split('-').count(), 2);
    }

    fn build_env() -> Environment {
        Environment::new(
            UserName::from_str("host-user").unwrap(),
            PathBuf::new(),
            PathBuf::new(),
        )
    }

    fn build_instance_from(args: &[&str], template: Option<&Template>) -> Instance {
        CreateCommand::try_parse_from(args).unwrap().build_instance(
            template,
            &build_env(),
            &build_image(),
            22,
            2,
            DataSize::new(GIB),
        )
    }

    fn resolve_disk_from(args: &[&str], template: Option<&Template>) -> DataSize {
        CreateCommand::try_parse_from(args)
            .unwrap()
            .resolve_disk(template)
    }

    fn build_image() -> Image {
        Image {
            distro: "debian".to_string(),
            display_name: "Debian".to_string(),
            version: "12".to_string(),
            codename: Some("bookworm".to_string()),
            tags: Vec::new(),
            arch: Arch::AMD64,
            base_url: String::new(),
            image_file: String::new(),
            checksum_file: String::new(),
            hash_alg: HashAlg::Sha512,
            eol: false,
        }
    }

    fn build_template() -> Template {
        Template::parse(
            r#"
version = 1
image = "debian:trixie"
user = "john"
cpus = 4
memory = "4G"
disk = "200G"
isolate = true
ports = ["8000:80"]
run = ["sudo apt update", "sudo apt install vim"]
"#,
        )
        .unwrap()
    }

    #[test]
    fn test_template_fills_values_that_are_not_given_on_the_command_line() {
        let template = build_template();
        let instance = build_instance_from(&["create", "web"], Some(&template));

        assert_eq!(instance.user.as_str(), "john");
        assert_eq!(instance.cpus, 4);
        assert_eq!(instance.mem.get_bytes(), 4 * GIB);
        assert_eq!(
            resolve_disk_from(&["create", "web"], Some(&template)).get_bytes(),
            200 * GIB
        );
        assert_eq!(instance.hostfwd.len(), 1);
        assert!(instance.isolate);
        assert_eq!(
            instance.execute,
            Some("sudo apt update && sudo apt install vim".to_string())
        );
    }

    #[test]
    fn test_command_line_arguments_override_the_template() {
        let template = build_template();
        let instance = build_instance_from(
            &[
                "create",
                "web",
                "--user",
                "janne",
                "--cpus",
                "8",
                "--memory",
                "2G",
                "--disk",
                "50G",
                "--port",
                "9000:90",
                "--execute",
                "echo hello",
                "--no-isolate",
            ],
            Some(&template),
        );

        assert_eq!(instance.user.as_str(), "janne");
        assert_eq!(instance.cpus, 8);
        assert_eq!(instance.mem.get_bytes(), 2 * GIB);
        let disk = resolve_disk_from(&["create", "web", "--disk", "50G"], Some(&template));
        assert_eq!(disk.get_bytes(), 50 * GIB);
        assert_eq!(instance.hostfwd.len(), 1);
        assert_eq!(instance.hostfwd[0].to_qemu(), "tcp:127.0.0.1:9000-:90");
        assert!(!instance.isolate);
        assert_eq!(instance.execute, Some("echo hello".to_string()));
    }

    #[test]
    fn test_defaults_apply_without_a_template() {
        let instance = build_instance_from(&["create", "web"], None);

        assert_eq!(instance.user.as_str(), "host-user");
        assert_eq!(instance.os.as_deref(), Some("debian:12"));
        assert_eq!(instance.cpus, 2);
        assert_eq!(instance.mem.get_bytes(), GIB);
        assert_eq!(
            resolve_disk_from(&["create", "web"], None),
            DEFAULT_DISK_SIZE
        );
        assert!(instance.hostfwd.is_empty());
        assert_eq!(instance.execute, None);
        assert!(!instance.isolate);
    }

    #[test]
    fn test_resolve_image_prefers_the_command_line_over_the_template() {
        let template = build_template();
        let resolve = |args: &[&str], template: Option<&Template>| {
            CreateCommand::try_parse_from(args)
                .unwrap()
                .resolve_image(template)
        };

        let image = resolve(&["create", "web", "-i", "ubuntu:noble"], Some(&template)).unwrap();
        assert_eq!(image.get_name(), "noble");

        let image = resolve(&["create", "web"], Some(&template)).unwrap();
        assert_eq!(image.get_name(), "trixie");

        assert!(resolve(&["create", "web"], None).is_none());
    }
}
