use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VmMethod {
    GetApiVersion,
    Stop,
    Quit,
    GetState,
    AddPortForward,
    RemovePortForward,
    CreateSnapshot,
    DeleteSnapshot,
    #[serde(other)]
    Unknown,
}

impl VmMethod {
    pub const API_VERSION: u64 = 1;

    pub fn find(name: String) -> Self {
        serde_json::from_value(Value::String(name)).unwrap_or(VmMethod::Unknown)
    }

    pub fn get_name(self) -> String {
        match serde_json::to_value(self) {
            Ok(Value::String(name)) => name,
            _ => String::new(),
        }
    }
}
