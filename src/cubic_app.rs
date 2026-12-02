use crate::commands::CommandDispatcher;
use crate::error::Error;
use crate::platform::{OsSystem, System};
use crate::view::Console;
use clap::Parser;
use std::sync::Arc;

pub struct CubicApp;

impl CubicApp {
    pub async fn run() -> i32 {
        let system: Arc<dyn System> = Arc::new(OsSystem::new());
        let console = &Console::new(Arc::clone(&system));
        let result = CommandDispatcher::parse()
            .dispatch(Arc::clone(&system), console)
            .await;
        if let Err(error) = &result {
            console.error(&error.to_string());
            if let Error::SystemCommandFailed(_, command, _) = error {
                console.debug(&format!("Command: {command}"));
            }
        }
        result.map_or(1, i32::from)
    }
}
