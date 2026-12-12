use crate::actions::LoadInstanceAction;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::instance::InstanceSerializer;
use crate::models::Instance;
use crate::ssh::{KnownHosts, SshConfig};

#[derive(Default)]
pub struct ModifyInstanceAction;

impl ModifyInstanceAction {
    pub fn new() -> Self {
        Self
    }

    pub fn run(
        &self,
        context: &Context,
        instance: &mut Instance,
        apply: impl FnOnce(&mut Instance),
    ) -> Result<()> {
        let system = context.get_system();
        let env = context.get_env();
        let path = env.get_instance_toml_config_file(&instance.name);
        match LoadInstanceAction::new().read(context, &instance.name) {
            Ok(fresh) => *instance = fresh,
            Err(Error::LoadInstanceConfigFailed { .. }) => {}
            Err(error) => return Err(error),
        }
        apply(instance);

        // Write every file before moving any into place, so a failed write changes nothing
        let toml = InstanceSerializer::new().serialize(instance)?;
        let config = SshConfig::new(env, instance).to_string();
        let config_path = env.get_ssh_config_file(&instance.name);
        let mut files = vec![(path, toml), (config_path, config)];
        if let Some(host_key) = &instance.ssh_host_key {
            let known_hosts = KnownHosts::new(&instance.name, host_key)?.to_string();
            files.push((env.get_ssh_known_hosts_file(&instance.name), known_hosts));
        }
        for (path, content) in &files {
            system.write_file(&path.with_added_extension("tmp"), content.as_bytes())?;
        }
        for (path, _) in &files {
            system.rename_file(&path.with_added_extension("tmp"), path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::platform::SystemMock;
    use crate::ssh::TestKeys;

    fn build_instance(cpus: u16) -> Instance {
        Instance {
            name: "test".to_string(),
            cpus,
            ..Instance::default()
        }
    }

    #[test]
    fn test_run_rereads_the_config_and_falls_back_on_a_broken_one() {
        let builder = ContextBuilder::new(SystemMock::new());
        builder.add_instances(vec![build_instance(4)]);
        let context = builder.build();
        let path = context.get_env().get_instance_toml_config_file("test");
        let mut instance = build_instance(2);
        let action = ModifyInstanceAction::new();

        let result = action.run(&context, &mut instance, |i| i.first_boot = true);
        result.unwrap();
        assert_eq!((instance.cpus, instance.first_boot), (4, true));
        let system = context.get_system();
        let env = context.get_env();
        let config = SshConfig::new(env, &instance).to_string();
        let written = system.read_file_to_string(&env.get_ssh_config_file("test"));
        assert_eq!(written.unwrap(), config);
        let known_hosts = env.get_ssh_known_hosts_file("test");
        assert!(!system.exists_path(&known_hosts));

        let host_key = TestKeys::build_public_key(1);
        let result = action.run(&context, &mut instance, |i| {
            i.ssh_host_key = Some(host_key.clone());
        });
        result.unwrap();
        let expected = KnownHosts::new("test", &host_key).unwrap().to_string();
        let written = system.read_file_to_string(&known_hosts);
        assert_eq!(written.unwrap(), expected);

        system.write_file(&path, b"cpus").unwrap();
        instance.cpus = 2;
        let result = action.run(&context, &mut instance, |i| i.first_boot = false);
        result.unwrap();
        let reloaded = LoadInstanceAction::new().read(&context, "test").unwrap();
        assert_eq!((reloaded.cpus, reloaded.first_boot), (2, false));
    }
}
