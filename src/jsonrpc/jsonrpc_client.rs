use crate::jsonrpc::JsonRpcClientError;
use crate::jsonrpc::jsonrpc_request::JsonRpcRequest;
use crate::jsonrpc::jsonrpc_response::JsonRpcResponse;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub struct JsonRpcClient<S> {
    stream: BufReader<S>,
    next_id: u64,
}

impl<S: AsyncRead + AsyncWrite + Unpin> JsonRpcClient<S> {
    pub fn new(stream: S) -> Self {
        JsonRpcClient {
            stream: BufReader::new(stream),
            next_id: 1,
        }
    }

    pub async fn request(
        &mut self,
        method: String,
        params: Option<Value>,
    ) -> Result<Value, JsonRpcClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = JsonRpcRequest::build_call(id.into(), method, params);
        let mut line = serde_json::to_string(&request).map_err(std::io::Error::from)?;
        line.push('\n');
        self.stream.get_mut().write_all(line.as_bytes()).await?;
        let mut reply = String::new();
        self.stream.read_line(&mut reply).await?;
        let response: JsonRpcResponse = serde_json::from_str(&reply)
            .map_err(|error| JsonRpcClientError::InvalidResponse(error.to_string()))?;
        if response.id != id {
            let reason = format!("unexpected id {}", response.id);
            return Err(JsonRpcClientError::InvalidResponse(reason));
        }
        match response.error {
            Some(error) => Err(JsonRpcClientError::Rpc(error)),
            None => Ok(response.result.unwrap_or_default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_rejects_a_reply_with_another_id() {
        let (stream, mut peer) = tokio::io::duplex(1024);
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":null}\n";
        peer.write_all(reply).await.unwrap();
        let mut client = JsonRpcClient::new(stream);

        let result = client.request("ping".to_string(), None).await;

        let expected = "unexpected id 2";
        assert!(matches!(result, Err(JsonRpcClientError::InvalidResponse(r)) if r == expected));
    }
}
