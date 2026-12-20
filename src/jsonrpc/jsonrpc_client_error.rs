use crate::jsonrpc::JsonRpcError;

#[derive(Debug)]
pub enum JsonRpcClientError {
    Io(std::io::Error),
    InvalidResponse(String),
    Rpc(JsonRpcError),
}

impl From<std::io::Error> for JsonRpcClientError {
    fn from(error: std::io::Error) -> Self {
        JsonRpcClientError::Io(error)
    }
}
