use crate::commands::Context;
use crate::error::{Error, Result};
use crate::models::{Instance, PortForward};
use crate::platform::{AsyncSocket, Listener};
use crate::qemu::QemuMonitorClient;
use crate::vm::VmState;
use crate::vm::vm_message::{
    API_VERSION, INVALID_PARAMS, INVALID_REQUEST, JSONRPC_VERSION, METHOD_NOT_FOUND, PARSE_ERROR,
    VmMessage, VmMethod,
};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use serde_json::Value;
use std::cell::Cell;
use std::convert::Infallible;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

const SERVER_ERROR: i64 = -32000;
const MAX_REQUEST: u64 = 64 * 1024;

pub struct VmServer<'a> {
    context: &'a Context,
    instance: Instance,
    path: PathBuf,
    listener: Box<dyn Listener>,
    state: Cell<VmState>,
}

impl<'a> VmServer<'a> {
    /// Returns None when another VM process already serves this instance.
    pub fn bind(context: &'a Context, instance: &Instance) -> Result<Option<Self>> {
        let system = context.get_system();
        let path = context.get_env().get_api_socket(&instance.name);
        if system.connect_socket(&path).is_ok() {
            return Ok(None);
        }
        system.remove_file(&path).ok();
        let listener = system.bind_socket(&path)?;
        Ok(Some(VmServer {
            context,
            instance: instance.clone(),
            path,
            listener,
            state: Cell::new(VmState::Starting),
        }))
    }

    pub async fn run(&self) -> Infallible {
        let mut clients = FuturesUnordered::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => if let Ok(socket) = accepted {
                    clients.push(self.handle_client(socket));
                },
                Some(()) = clients.next(), if !clients.is_empty() => {}
            }
        }
    }

    async fn handle_client(&self, socket: Box<dyn AsyncSocket>) {
        let mut client = BufReader::new(socket);
        loop {
            let mut line = String::new();
            let read = (&mut client).take(MAX_REQUEST).read_line(&mut line).await;
            if !matches!(read, Ok(1..)) || !line.ends_with('\n') {
                return;
            }
            let response = match serde_json::from_str(&line) {
                Ok(VmMessage::Request {
                    jsonrpc,
                    id,
                    method,
                    params,
                }) if jsonrpc == JSONRPC_VERSION && VmMessage::is_valid_id(&id) => {
                    let notification = id.is_none();
                    let id = id.unwrap_or_default();
                    let response = match VmMethod::build(method, params) {
                        Ok(method) => self.answer_request(id, method).await,
                        Err(_) => VmMessage::build_error(id, INVALID_PARAMS, "Invalid params"),
                    };
                    if notification {
                        continue;
                    }
                    response
                }
                Err(e) if e.is_syntax() || e.is_eof() => {
                    VmMessage::build_error(Value::Null, PARSE_ERROR, "Parse error")
                }
                _ => VmMessage::build_error(Value::Null, INVALID_REQUEST, "Invalid Request"),
            };
            let Ok(mut reply) = serde_json::to_string(&response) else {
                return;
            };
            reply.push('\n');
            if client.get_mut().write_all(reply.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    async fn answer_request(&self, id: Value, method: VmMethod) -> VmMessage {
        let socket = self.context.get_env().get_qemu_socket(&self.instance.name);
        let monitor = &mut self.context.get_monitor(socket, &self.instance);
        let result = match method {
            VmMethod::GetApiVersion => Ok(API_VERSION.into()),
            VmMethod::Stop => self.stop(monitor).await,
            VmMethod::Quit => self.quit(monitor).await,
            VmMethod::GetState => serde_json::to_value(self.state.get()).map_err(Into::into),
            VmMethod::AddPortForward(port) => {
                let fwd = port.get_port_forward();
                self.add_port_forward(monitor, fwd).await
            }
            VmMethod::RemovePortForward(port) => {
                let fwd = port.get_port_forward();
                self.remove_port_forward(monitor, fwd).await
            }
            VmMethod::Unknown => {
                return VmMessage::build_error(id, METHOD_NOT_FOUND, "Method not found");
            }
        };
        match result {
            Ok(value) => VmMessage::build_result(id, value),
            Err(e) => {
                self.context.get_console().error(&e.to_string());
                VmMessage::build_error(id, SERVER_ERROR, &Self::get_cause(e))
            }
        }
    }

    async fn stop(&self, monitor: &mut QemuMonitorClient) -> Result<Value> {
        monitor.stop().await?;
        self.state.set(VmState::Stopping);
        let name = &self.instance.name;
        let console = self.context.get_console();
        console.notice(&format!("Stopping VM instance '{name}'"));
        Ok(Value::Null)
    }

    async fn quit(&self, monitor: &mut QemuMonitorClient) -> Result<Value> {
        monitor.quit().await?;
        self.state.set(VmState::Stopping);
        let name = &self.instance.name;
        let console = self.context.get_console();
        console.notice(&format!("Killing VM instance '{name}'"));
        Ok(Value::Null)
    }

    async fn add_port_forward(
        &self,
        monitor: &mut QemuMonitorClient,
        fwd: PortForward,
    ) -> Result<Value> {
        monitor.add_hostfwd(&fwd).await?;
        let console = self.context.get_console();
        console.notice(&format!("Added port forward {fwd}"));
        Ok(Value::Null)
    }

    async fn remove_port_forward(
        &self,
        monitor: &mut QemuMonitorClient,
        fwd: PortForward,
    ) -> Result<Value> {
        monitor.remove_hostfwd(&fwd).await?;
        let console = self.context.get_console();
        console.notice(&format!("Removed port forward {fwd}"));
        Ok(Value::Null)
    }

    fn get_cause(error: Error) -> String {
        match error {
            Error::PortForwardFailed(_, _, output) => output,
            error => error.to_string(),
        }
    }

    pub fn set_running(&self) {
        if self.state.get() == VmState::Starting {
            self.state.set(VmState::Running);
            let name = &self.instance.name;
            let console = self.context.get_console();
            console.notice(&format!("Started VM instance '{name}'"));
        }
    }
}

impl Drop for VmServer<'_> {
    fn drop(&mut self) {
        self.context.get_system().remove_file(&self.path).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{ContextBuilder, QMP_REPLIES};
    use crate::models::Environment;
    use crate::platform::{AsyncSocketFuture, FileSystem, SystemMock};
    use crate::vm::VmClient;
    use std::sync::Arc;
    use std::time::Duration;

    fn build_instance() -> Instance {
        Instance {
            name: "test".to_string(),
            ..Instance::default()
        }
    }

    #[test]
    fn test_bind_yields_to_a_vm_that_already_answers() {
        let path = Environment::default().get_api_socket("test");
        let context = ContextBuilder::new(SystemMock::new().add_socket(path, b"")).build();

        let result = VmServer::bind(&context, &build_instance());

        assert!(matches!(result, Ok(None)));
    }

    #[test]
    fn test_bind_replaces_a_leftover_socket_file() {
        let env = Environment::default();
        let path = env.get_api_socket("test");
        let builder = ContextBuilder::new(SystemMock::new().add_file(&path, b""));
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        let _server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();

        assert!(!system.exists_path(&path));
        assert!(VmClient::new(system, &env, &build_instance()).is_running());
    }

    async fn ask(server: &VmServer<'_>, line: &str) -> String {
        let (socket, mut peer) = tokio::io::duplex(2 * MAX_REQUEST as usize);
        peer.write_all(line.as_bytes()).await.unwrap();
        peer.shutdown().await.unwrap();
        server.handle_client(Box::new(socket)).await;
        let mut reply = String::new();
        peer.read_to_string(&mut reply).await.unwrap();
        reply
    }

    fn build_context(qmp: &[u8]) -> (Arc<SystemMock>, Context) {
        let path = Environment::default().get_qemu_socket("test");
        let builder = ContextBuilder::new(SystemMock::new().add_socket(path, qmp));
        let system = Arc::clone(builder.get_system());
        (system, builder.build())
    }

    fn get_qmp(system: &SystemMock) -> String {
        system.get_socket_output(Environment::default().get_qemu_socket("test"))
    }

    fn build_request(method: &str) -> String {
        format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{method}\"}}\n")
    }

    fn build_port_request(method: &str) -> String {
        let port = r#"{"protocol":"tcp","host-ip":"127.0.0.1","host-port":8080,"guest-port":80}"#;
        format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{method}\",\"params\":{port}}}\n")
    }

    #[tokio::test]
    async fn test_qemu_requests_reach_qemu_reply_and_get_logged() {
        let cases = [
            (
                build_request("stop"),
                "system_powerdown",
                "Stopping VM instance 'test'",
            ),
            (
                build_request("quit"),
                "\"quit\"",
                "Killing VM instance 'test'",
            ),
            (
                build_port_request("add-port-forward"),
                "hostfwd_add net0 tcp:127.0.0.1:8080-:80",
                "Added port forward 127.0.0.1:8080:80/tcp",
            ),
            (
                build_port_request("remove-port-forward"),
                "hostfwd_remove net0 tcp:127.0.0.1:8080",
                "Removed port forward 127.0.0.1:8080:80/tcp",
            ),
        ];
        for (request, command, log) in cases {
            let (system, context) = build_context(QMP_REPLIES);
            let server = VmServer::bind(&context, &build_instance())
                .unwrap()
                .unwrap();

            let reply = ask(&server, &request).await;

            assert_eq!(reply, "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":null}\n");
            assert!(get_qmp(&system).contains(command), "{command}");
            assert_eq!(system.get_output(), format!("{log}\n"));
        }
    }

    #[tokio::test]
    async fn test_answers_each_request_on_a_connection_until_one_is_too_long() {
        let (system, context) = build_context(QMP_REPLIES);
        let server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();
        let lines = [
            "not json",
            r#"{"jsonrpc":"2.0""#,
            r#"{"jsonrpc":"2.0","id":5,"result":null}"#,
            r#"{"foo":1}"#,
            r#"[{"jsonrpc":"2.0","id":3,"method":"get-api-version"}]"#,
            r#"{"jsonrpc":"1.0","method":"get-api-version"}"#,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"get-api-version"}"#,
            r#"{"jsonrpc":"2.0","method":"jump"}"#,
            r#"{"jsonrpc":"2.0","id":null,"method":"jump","params":{"x":1}}"#,
            r#"{"jsonrpc":"2.0","id":"abc","method":"add-port-forward","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":-9,"method":"get-api-version"}"#,
            &"x".repeat(MAX_REQUEST as usize),
        ];

        let reply = ask(&server, &format!("{}\n", lines.join("\n"))).await;

        let replies: Vec<&str> = reply.lines().collect();
        assert_eq!(replies.len(), 10);
        let errors = [
            ("null", -32700),
            ("null", -32700),
            ("null", -32600),
            ("null", -32600),
            ("null", -32600),
            ("null", -32600),
            ("null", -32600),
            ("null", -32601),
            (r#""abc""#, -32602),
        ];
        for (reply, (id, code)) in replies.iter().zip(errors) {
            let expected = format!(r#""id":{id},"error":{{"code":{code}"#);
            assert!(reply.contains(&expected), "{reply}");
        }
        assert_eq!(replies[9], r#"{"jsonrpc":"2.0","id":-9,"result":1}"#);
        assert!(get_qmp(&system).is_empty());
    }

    #[tokio::test]
    async fn test_get_state_follows_the_lifecycle() {
        let (system, context) = build_context(QMP_REPLIES);
        let server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();
        let get_state = build_request("get-state");

        let reply = ask(&server, &get_state).await;
        assert!(reply.contains(r#""result":"starting""#));

        server.set_running();
        let reply = ask(&server, &get_state).await;
        assert!(reply.contains(r#""result":"running""#));
        assert_eq!(system.get_output(), "Started VM instance 'test'\n");

        ask(&server, &build_request("stop")).await;
        server.set_running();
        let reply = ask(&server, &get_state).await;
        assert!(reply.contains(r#""result":"stopping""#));
    }

    #[tokio::test]
    async fn test_port_forward_reaches_qemu_and_reports_its_error() {
        let qmp = concat!(
            "{\"QMP\": {}}\n{\"return\": {}, \"id\": \"0\"}\n",
            "{\"return\": \"Could not set up host forwarding rule\\r\\n\", \"id\": \"1\"}\n",
        );
        let (system, context) = build_context(qmp.as_bytes());
        let server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();
        let request = build_port_request("add-port-forward");

        let reply = ask(&server, &request).await;

        assert!(reply.contains(r#""message":"Could not set up host forwarding rule""#));
        let qmp = get_qmp(&system);
        assert!(qmp.ends_with("hostfwd_add net0 tcp:127.0.0.1:8080-:80\"}}"));
        assert_eq!(
            system.get_output(),
            "error: Cannot change port forward rule 127.0.0.1:8080:80/tcp on VM instance 'test' \
             (Could not set up host forwarding rule)\n"
        );
    }

    struct QueuedListener(std::sync::Mutex<Vec<Box<dyn AsyncSocket>>>);

    impl Listener for QueuedListener {
        fn accept(&self) -> AsyncSocketFuture<'_> {
            match self.0.lock().unwrap().pop() {
                Some(socket) => Box::pin(std::future::ready(Ok(socket))),
                None => Box::pin(std::future::pending()),
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn test_silent_client_does_not_hold_up_the_next_one() {
        let (_, context) = build_context(QMP_REPLIES);
        let mut server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();
        let (silent, _silent_peer) = tokio::io::duplex(1024);
        let (asking, mut peer) = tokio::io::duplex(1024);
        let accepted: Vec<Box<dyn AsyncSocket>> = vec![Box::new(asking), Box::new(silent)];
        server.listener = Box::new(QueuedListener(std::sync::Mutex::new(accepted)));
        let request = build_request("get-state");
        peer.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        let mut peer = BufReader::new(peer);

        let read = tokio::time::timeout(Duration::from_secs(1), peer.read_line(&mut reply));
        tokio::select! {
            never = server.run() => match never {},
            read = read => read.unwrap().unwrap(),
        };

        assert!(reply.contains(r#""result":"starting""#));
    }
}
