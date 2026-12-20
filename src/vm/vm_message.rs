use crate::error::Result;
use crate::vm::VmPort;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const JSONRPC_VERSION: &str = "2.0";
const ID: u64 = 1;
pub const API_VERSION: u64 = 1;
pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;

#[derive(Debug, Serialize, Deserialize)]
pub struct VmError {
    pub code: i64,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "kebab-case")]
pub enum VmMethod {
    GetApiVersion,
    Stop,
    Quit,
    GetState,
    AddPortForward(VmPort),
    RemovePortForward(VmPort),
    #[serde(other)]
    Unknown,
}

impl VmMethod {
    pub fn build(method: String, params: Option<Value>) -> serde_json::Result<Self> {
        let mut value = serde_json::json!({ "method": method });
        if let Ok(VmMethod::Unknown) = serde_json::from_value(value.clone()) {
            return Ok(VmMethod::Unknown);
        }
        if let Some(params) = params {
            value["params"] = params;
        }
        serde_json::from_value(value)
    }
}

// Serde tries the variants in order, so a reply never parses as a request
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VmMessage {
    Request {
        jsonrpc: String,
        // Absent for a notification, which gets no reply
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "VmMessage::deserialize_id"
        )]
        id: Option<Value>,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        params: Option<Value>,
    },
    Result {
        jsonrpc: String,
        id: Value,
        result: Value,
    },
    Error {
        jsonrpc: String,
        id: Value,
        error: VmError,
    },
}

impl VmMessage {
    pub fn build_request(method: VmMethod) -> Result<Self> {
        let mut value = serde_json::to_value(method)?;
        let params = value.get_mut("params").map(Value::take);
        Ok(VmMessage::Request {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: Some(ID.into()),
            method: value["method"].as_str().unwrap_or_default().to_string(),
            params,
        })
    }

    pub fn build_result(id: Value, result: Value) -> Self {
        VmMessage::Result {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result,
        }
    }

    pub fn build_error(id: Value, code: i64, message: &str) -> Self {
        VmMessage::Error {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            error: VmError {
                code,
                message: message.to_string(),
            },
        }
    }

    pub fn is_valid_id(id: &Option<Value>) -> bool {
        let Some(id) = id else {
            return true;
        };
        id.is_null() || id.is_string() || id.is_i64() || id.is_u64()
    }

    // Keeps an explicit null id apart from a missing one
    fn deserialize_id<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Option<Value>, D::Error> {
        Value::deserialize(deserializer).map(Some)
    }
}
