use crate::jsonrpc::jsonrpc_version::JsonRpcVersion;
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Serde tries the variants in order, so only a request without id is a notification
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum JsonRpcRequest {
    Call {
        jsonrpc: JsonRpcVersion,
        id: Value,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<Value>,
    },
    Notification {
        jsonrpc: JsonRpcVersion,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<Value>,
    },
}

impl JsonRpcRequest {
    pub fn build_call(id: Value, method: String, params: Option<Value>) -> Self {
        JsonRpcRequest::Call {
            jsonrpc: JsonRpcVersion::V2,
            id,
            method,
            params,
        }
    }

    pub fn is_valid_id(id: &Value) -> bool {
        id.is_null() || id.is_string() || id.is_i64() || id.is_u64()
    }
}
