use crate::jsonrpc::JsonRpcError;
use serde_json::Value;

pub trait JsonRpcHandler {
    async fn on_request(
        &self,
        method: String,
        params: Option<Value>,
    ) -> Result<Value, JsonRpcError>;
}
