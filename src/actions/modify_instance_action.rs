use crate::actions::LoadInstanceAction;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::instance::InstanceSerializer;
use crate::models::Instance;
use crate::platform::Access;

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
            Err(Error::InvalidInstanceConfig { .. }) => {}
            Err(error) => return Err(error),
        }
        apply(instance);
        let temp_path = path.with_added_extension("tmp");
        let content = InstanceSerializer::new().serialize(instance)?;
        system.write_file(&temp_path, content.as_bytes(), Access::Normal)?;
        system.rename_file(&temp_path, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::ContextBuilder;
    use crate::platform::SystemMock;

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
        system.write_file(&path, b"cpus", Access::Normal).unwrap();
        instance.cpus = 2;
        let result = action.run(&context, &mut instance, |i| i.first_boot = false);
        result.unwrap();
        let reloaded = LoadInstanceAction::new().read(&context, "test").unwrap();
        assert_eq!((reloaded.cpus, reloaded.first_boot), (2, false));
    }
}
