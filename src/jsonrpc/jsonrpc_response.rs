use crate::jsonrpc::jsonrpc_version::JsonRpcVersion;
use crate::jsonrpc::{JsonRpcError, JsonRpcErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRpcResponse {
    pub jsonrpc: JsonRpcVersion,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    pub fn build(id: Value, result: Result<Value, JsonRpcError>) -> Self {
        let (result, error) = match result {
            Ok(value) => (Some(value), None),
            Err(error) => (None, Some(error)),
        };
        JsonRpcResponse {
            jsonrpc: JsonRpcVersion::V2,
            id,
            result,
            error,
        }
    }

    pub fn build_error(code: JsonRpcErrorCode, message: &str) -> Self {
        Self::build(Value::Null, Err(JsonRpcError::build(code, message)))
    }
}
