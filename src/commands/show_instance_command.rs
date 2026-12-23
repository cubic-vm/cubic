use crate::actions::LoadInstanceAction;
use crate::commands::{self, Command};
use crate::error::Result;
use crate::models::DataSize;
use crate::qcow::QcowReader;
use crate::ssh::HostKeyChecker;
use crate::util;
use crate::view::MapView;
use clap::Parser;

/// Show a VM instance
#[derive(Parser)]
pub struct ShowInstanceCommand {
    #[clap(flatten)]
    pub instance: commands::InstanceArg,

    #[clap(flatten)]
    pub all: commands::AllInfoArg,
}

impl Command for ShowInstanceCommand {
    async fn run(&self, context: &commands::Context) -> Result<u8> {
        let env = context.get_env();

        let instance = LoadInstanceAction::new().run(context, self.instance.value.as_str())?;
        let ssh_key = env.get_ssh_private_key_file(&instance.name);

        let mut view = MapView::new();
        if let Some(os) = &instance.os {
            view.add("OS", os);
        }
        let state = context.get_vm(&instance).get_state().await;
        view.add("State", state.get_name());
        view.add("Arch", &instance.arch.to_string());
        view.add("vCPUs", &instance.cpus.to_string());
        view.add("Memory", &instance.mem.to_size());
        let image_file = env.get_instance_image_file(&instance.name);
        let system = context.get_system();
        let qcow = QcowReader::new().read(system, &image_file).ok();
        if let Some(qcow) = &qcow {
            let used = system.get_metadata(&image_file).map_or(0, |m| m.disk_size);
            let used = DataSize::new(used as usize);
            view.add("Disk Used", &used.to_size());
            view.add("Disk Total", &qcow.virtual_size.to_size());
        }
        view.add("User", instance.user.as_str());
        view.add("Isolated", util::to_yes_no(instance.isolate));

        // Port forwarding
        for (index, rule) in instance.hostfwd.iter().enumerate() {
            let key = if index == 0 { "Forward" } else { "" };
            view.add(key, &rule.to_string());
        }

        let snapshots = qcow.map(|qcow| qcow.snapshots).unwrap_or_default();
        for (index, snapshot) in snapshots.iter().enumerate() {
            let key = if index == 0 { "Snapshots" } else { "" };
            view.add(key, &snapshot.name);
        }

        if self.all.value {
            let config_file = env.get_instance_toml_config_file(&instance.name);
            view.add("SSH Port", &instance.ssh_port.to_string());
            view.add("Disk Image", &image_file.display().to_string());
            view.add("Config", &config_file.display().to_string());
            view.add("SSH Key", &ssh_key.display().to_string());
            if let Some(host_key) = &instance.ssh_host_key {
                view.add(
                    "SSH Host Key",
                    &HostKeyChecker::new().get_fingerprint(host_key),
                );
            }
            let ssh_config = env.get_ssh_config_file(&instance.name);
            let ssh_command = if context.get_system().exists_path(&ssh_config) {
                format!("ssh -F \"{}\" {}", ssh_config.display(), instance.name)
            } else {
                let port = instance.ssh_port;
                let user = &instance.user;
                format!("ssh -i {} -p {port} {user}@localhost", ssh_key.display())
            };
            view.add("SSH", &ssh_command);
        }

        view.print(context.get_console());

        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::models::{Arch, DataSize, Instance, InstanceName, UserName};
    use crate::platform::{FileSystem, SystemMock};
    use crate::ssh::TestKeys;
    use std::str::FromStr;
    use std::sync::Arc;

    #[tokio::test]
    async fn test_show_basic_fields() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            arch: Arch::AMD64,
            user: UserName::from_str("myuser").unwrap(),
            cpus: 1,
            mem: DataSize::new(1024),
            os: Some("ubuntu:24.04".to_string()),
            ssh_port: 9000,
            hostfwd: vec!["127.0.0.1:4000:40/tcp".parse().unwrap()],
            ..Instance::default()
        }]);
        builder.add_disk_image("test", 512 * 1024, 1048576, &[]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        ShowInstanceCommand {
            instance: InstanceName::from_str("test").unwrap().into(),
            all: false.into(),
        }
        .run(&context)
        .await
        .unwrap();

        assert_eq!(
            system.get_output(),
            "\
OS:         ubuntu:24.04
State:      stopped
Arch:       x86-64
vCPUs:      1
Memory:     1024 B
Disk Used:  512 K
Disk Total: 1024 K
User:       myuser
Isolated:   no
Forward:    127.0.0.1:4000:40/tcp
"
        );
    }

    #[tokio::test]
    async fn test_show_all_fields() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![Instance {
            name: "test".to_string(),
            arch: Arch::ARM64,
            user: UserName::from_str("john").unwrap(),
            cpus: 2,
            mem: DataSize::new(1),
            ssh_port: 8000,
            hostfwd: vec![
                "127.0.0.1:4000:40/tcp".parse().unwrap(),
                "0.0.0.0:80:8000/udp".parse().unwrap(),
            ],
            isolate: true,
            ssh_host_key: Some(TestKeys::build_public_key(1)),
            ..Instance::default()
        }]);
        builder.add_disk_image("test", 1024, 2048, &["clean", "before-upgrade"]);
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        let env = context.get_env();
        let disk_image = env.get_instance_image_file("test");
        let config = env.get_instance_toml_config_file("test");
        let ssh_key = env.get_ssh_private_key_file("test");

        ShowInstanceCommand {
            instance: InstanceName::from_str("test").unwrap().into(),
            all: true.into(),
        }
        .run(&context)
        .await
        .unwrap();

        assert_eq!(
            system.get_output(),
            format!(
                "\
State:        stopped
Arch:         aarch64
vCPUs:        2
Memory:       1 B
Disk Used:    1024 B
Disk Total:   2048 B
User:         john
Isolated:     yes
Forward:      127.0.0.1:4000:40/tcp
              0.0.0.0:80:8000/udp
Snapshots:    clean
              before-upgrade
SSH Port:     8000
Disk Image:   {}
Config:       {}
SSH Key:      {}
SSH Host Key: SHA256:fe85JkIjo8VPe+XqXJGH5Mau1EMFdK1OdKvJUFicyA8
SSH:          ssh -i {} -p 8000 john@localhost
",
                disk_image.display(),
                config.display(),
                ssh_key.display(),
                ssh_key.display()
            )
        );

        let ssh_config = env.get_ssh_config_file("test");
        system.write_file(&ssh_config, b"").unwrap();
        ShowInstanceCommand {
            instance: InstanceName::from_str("test").unwrap().into(),
            all: true.into(),
        }
        .run(&context)
        .await
        .unwrap();
        let expected = format!("SSH:          ssh -F \"{}\" test\n", ssh_config.display());
        assert!(system.get_output().ends_with(&expected));
    }
}
