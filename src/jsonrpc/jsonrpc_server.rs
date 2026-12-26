use crate::jsonrpc::jsonrpc_request::JsonRpcRequest;
use crate::jsonrpc::jsonrpc_response::JsonRpcResponse;
use crate::jsonrpc::{JsonRpcErrorCode, JsonRpcHandler};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

const MAX_LINE: u64 = 64 * 1024;

pub struct JsonRpcServer<'a, H> {
    handler: &'a H,
}

impl<'a, H: JsonRpcHandler> JsonRpcServer<'a, H> {
    pub fn new(handler: &'a H) -> Self {
        JsonRpcServer { handler }
    }

    pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: S) {
        let mut stream = BufReader::new(stream);
        loop {
            let mut line = String::new();
            let read = (&mut stream).take(MAX_LINE).read_line(&mut line).await;
            if !matches!(read, Ok(1..)) || !line.ends_with('\n') {
                return;
            }
            let Some(response) = self.answer_line(&line).await else {
                continue;
            };
            let Ok(mut reply) = serde_json::to_string(&response) else {
                return;
            };
            reply.push('\n');
            if stream.get_mut().write_all(reply.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    async fn answer_line(&self, line: &str) -> Option<JsonRpcResponse> {
        match serde_json::from_str(line) {
            Ok(JsonRpcRequest::Call {
                id, method, params, ..
            }) if JsonRpcRequest::is_valid_id(&id) => {
                let result = self.handler.on_request(method, params);
                Some(JsonRpcResponse::build(id, result.await))
            }
            Ok(JsonRpcRequest::Notification { method, params, .. }) => {
                let result = self.handler.on_request(method, params);
                result.await.ok();
                None
            }
            Err(e) if e.is_syntax() || e.is_eof() => {
                let code = JsonRpcErrorCode::PARSE_ERROR;
                Some(JsonRpcResponse::build_error(code, "Parse error"))
            }
            _ => {
                let code = JsonRpcErrorCode::INVALID_REQUEST;
                Some(JsonRpcResponse::build_error(code, "Invalid Request"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsonrpc::JsonRpcError;
    use serde_json::Value;
    use std::cell::RefCell;

    struct EchoHandler(RefCell<Vec<String>>);

    impl JsonRpcHandler for EchoHandler {
        async fn on_request(
            &self,
            method: String,
            params: Option<Value>,
        ) -> Result<Value, JsonRpcError> {
            self.0.borrow_mut().push(method.clone());
            match method.as_str() {
                "echo" => Ok(params.unwrap_or_default()),
                _ => {
                    let code = JsonRpcErrorCode::METHOD_NOT_FOUND;
                    Err(JsonRpcError::build(code, "Method not found"))
                }
            }
        }
    }

    #[tokio::test]
    async fn test_answers_each_request_on_a_connection_until_one_is_too_long() {
        let handler = EchoHandler(RefCell::new(Vec::new()));
        let lines = [
            "not json",
            r#"{"jsonrpc":"2.0""#,
            r#"[{"jsonrpc":"2.0","id":3,"method":"echo"}]"#,
            r#"{"jsonrpc":"1.0","method":"echo"}"#,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"echo"}"#,
            r#"{"jsonrpc":"2.0","method":"jump"}"#,
            r#"{"jsonrpc":"2.0","id":null,"method":"jump"}"#,
            r#"{"jsonrpc":"2.0","id":"abc","method":"jump"}"#,
            r#"{"jsonrpc":"2.0","id":-9,"method":"echo","params":{"x":1}}"#,
            &"x".repeat(MAX_LINE as usize),
        ];
        let (socket, mut peer) = tokio::io::duplex(2 * MAX_LINE as usize);
        let input = format!("{}\n", lines.join("\n"));
        peer.write_all(input.as_bytes()).await.unwrap();
        peer.shutdown().await.unwrap();

        JsonRpcServer::new(&handler).serve(socket).await;

        let mut reply = String::new();
        peer.read_to_string(&mut reply).await.unwrap();
        let replies: Vec<&str> = reply.lines().collect();
        assert_eq!(replies.len(), 8);
        let errors = [
            ("null", -32700),
            ("null", -32700),
            ("null", -32600),
            ("null", -32600),
            ("null", -32600),
            ("null", -32601),
            (r#""abc""#, -32601),
        ];
        for (reply, (id, code)) in replies.iter().zip(errors) {
            let expected = format!(r#""id":{id},"error":{{"code":{code}"#);
            assert!(reply.contains(&expected), "{reply}");
        }
        assert_eq!(replies[7], r#"{"jsonrpc":"2.0","id":-9,"result":{"x":1}}"#);
        assert_eq!(*handler.0.borrow(), ["jump", "jump", "jump", "echo"]);
    }
}
