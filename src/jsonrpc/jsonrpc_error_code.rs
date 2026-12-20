use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(from = "i64", into = "i64")]
pub enum JsonRpcErrorCode {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    ServerError,
    Other(i64),
}

impl JsonRpcErrorCode {
    const PARSE_ERROR: i64 = -32700;
    const INVALID_REQUEST: i64 = -32600;
    const METHOD_NOT_FOUND: i64 = -32601;
    const INVALID_PARAMS: i64 = -32602;
    const SERVER_ERROR: i64 = -32000;
}

impl From<i64> for JsonRpcErrorCode {
    fn from(code: i64) -> Self {
        match code {
            JsonRpcErrorCode::PARSE_ERROR => JsonRpcErrorCode::ParseError,
            JsonRpcErrorCode::INVALID_REQUEST => JsonRpcErrorCode::InvalidRequest,
            JsonRpcErrorCode::METHOD_NOT_FOUND => JsonRpcErrorCode::MethodNotFound,
            JsonRpcErrorCode::INVALID_PARAMS => JsonRpcErrorCode::InvalidParams,
            JsonRpcErrorCode::SERVER_ERROR => JsonRpcErrorCode::ServerError,
            code => JsonRpcErrorCode::Other(code),
        }
    }
}

impl From<JsonRpcErrorCode> for i64 {
    fn from(code: JsonRpcErrorCode) -> Self {
        match code {
            JsonRpcErrorCode::ParseError => JsonRpcErrorCode::PARSE_ERROR,
            JsonRpcErrorCode::InvalidRequest => JsonRpcErrorCode::INVALID_REQUEST,
            JsonRpcErrorCode::MethodNotFound => JsonRpcErrorCode::METHOD_NOT_FOUND,
            JsonRpcErrorCode::InvalidParams => JsonRpcErrorCode::INVALID_PARAMS,
            JsonRpcErrorCode::ServerError => JsonRpcErrorCode::SERVER_ERROR,
            JsonRpcErrorCode::Other(code) => code,
        }
    }
}
