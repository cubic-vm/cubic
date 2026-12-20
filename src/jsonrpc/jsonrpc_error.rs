use crate::jsonrpc::JsonRpcErrorCode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: JsonRpcErrorCode,
    pub message: String,
}

impl JsonRpcError {
    pub fn build(code: JsonRpcErrorCode, message: &str) -> Self {
        JsonRpcError {
            code,
            message: message.to_string(),
        }
    }
}
