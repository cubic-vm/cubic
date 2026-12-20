use serde::{Deserialize, Serialize};

// Accepts only "2.0", so any other version fails to parse
#[derive(Debug, Serialize, Deserialize)]
pub enum JsonRpcVersion {
    #[serde(rename = "2.0")]
    V2,
}
