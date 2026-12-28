use crate::actions::LoadInstanceAction;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::jsonrpc::{JsonRpcError, JsonRpcErrorCode, JsonRpcHandler, JsonRpcServer};
use crate::models::{Instance, PortForward};
use crate::platform::Listener;
use crate::ssh::SshClient;
use crate::util;
use crate::vm::VmPort;
use crate::vm::VmState;
use crate::vm::vm_method::VmMethod;
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use serde_json::Value;
use std::cell::Cell;
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;

const SYNC_TIMEOUT: Duration = Duration::from_secs(5);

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
        let server = JsonRpcServer::new(self);
        let mut clients = FuturesUnordered::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => if let Ok(socket) = accepted {
                    clients.push(server.serve(socket));
                },
                Some(()) = clients.next(), if !clients.is_empty() => {}
            }
        }
    }

    fn read_port(params: Option<Value>) -> std::result::Result<PortForward, JsonRpcError> {
        match serde_json::from_value::<VmPort>(params.unwrap_or_default()) {
            Ok(port) => Ok(port.get_port_forward()),
            Err(_) => Err(Self::build_invalid_params()),
        }
    }

    fn read_snapshot(params: Option<Value>) -> std::result::Result<String, JsonRpcError> {
        match params.unwrap_or_default()["name"].as_str() {
            Some(name) if util::is_name(name) => Ok(name.to_string()),
            _ => Err(Self::build_invalid_params()),
        }
    }

    fn build_invalid_params() -> JsonRpcError {
        JsonRpcError::build(JsonRpcErrorCode::INVALID_PARAMS, "Invalid params")
    }

    fn get_cause(error: Error) -> String {
        match error {
            Error::PortForwardFailed(_, _, output) | Error::VmRequestFailed(_, output) => output,
            error => error.to_string(),
        }
    }

    async fn sync_guest(&self) -> Result<bool> {
        let name = self.instance.name.clone();
        let mut instance = LoadInstanceAction::new().read(self.context, &name)?;
        let mut ssh = SshClient::new(self.context);
        let Some(session) = ssh.try_login(&mut instance).await? else {
            return Ok(false);
        };
        ssh.set_cmd(Some("sync".to_string()));
        let channel = ssh.open_session_channel(&session, &name).await?;
        Ok(ssh.shell(&name, channel).await? == 0)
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

impl JsonRpcHandler for VmServer<'_> {
    async fn on_request(
        &self,
        method: String,
        params: Option<Value>,
    ) -> std::result::Result<Value, JsonRpcError> {
        let socket = self.context.get_env().get_qemu_socket(&self.instance.name);
        let monitor = &mut self.context.get_monitor(socket, &self.instance);
        let name = &self.instance.name;
        let console = self.context.get_console();
        let result = match (VmMethod::find(method), params) {
            (VmMethod::Unknown, _) => {
                let code = JsonRpcErrorCode::METHOD_NOT_FOUND;
                return Err(JsonRpcError::build(code, "Method not found"));
            }
            (VmMethod::AddPortForward, params) => {
                let fwd = Self::read_port(params)?;
                monitor.add_hostfwd(&fwd).await.map(|()| {
                    console.notice(&format!("Added port forward {fwd}"));
                    Value::Null
                })
            }
            (VmMethod::RemovePortForward, params) => {
                let fwd = Self::read_port(params)?;
                monitor.remove_hostfwd(&fwd).await.map(|()| {
                    console.notice(&format!("Removed port forward {fwd}"));
                    Value::Null
                })
            }
            (VmMethod::CreateSnapshot, params) => {
                let snapshot = Self::read_snapshot(params)?;
                let sync = tokio::time::timeout(SYNC_TIMEOUT, self.sync_guest());
                if !matches!(sync.await, Ok(Ok(true))) {
                    console.debug("Taking the snapshot without syncing the guest first");
                }
                monitor.create_snapshot(&snapshot).await.map(|()| {
                    console.notice(&format!("Created snapshot '{snapshot}'"));
                    Value::Null
                })
            }
            (VmMethod::DeleteSnapshot, params) => {
                let snapshot = Self::read_snapshot(params)?;
                monitor.delete_snapshot(&snapshot).await.map(|()| {
                    console.notice(&format!("Deleted snapshot '{snapshot}'"));
                    Value::Null
                })
            }
            (VmMethod::GetApiVersion, None) => Ok(VmMethod::API_VERSION.into()),
            (VmMethod::Stop, None) => monitor.stop().await.map(|()| {
                self.state.set(VmState::Stopping);
                console.notice(&format!("Stopping VM instance '{name}'"));
                Value::Null
            }),
            (VmMethod::Quit, None) => monitor.quit().await.map(|()| {
                self.state.set(VmState::Stopping);
                console.notice(&format!("Killing VM instance '{name}'"));
                Value::Null
            }),
            (VmMethod::GetState, None) => {
                serde_json::to_value(self.state.get()).map_err(Into::into)
            }
            (_, Some(_)) => return Err(Self::build_invalid_params()),
        };
        result.map_err(|e| {
            console.error(&e.to_string());
            JsonRpcError::build(JsonRpcErrorCode::SERVER_ERROR, &Self::get_cause(e))
        })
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
    use crate::platform::{AsyncSocket, AsyncSocketFuture, FileSystem, SystemMock};
    use crate::vm::VmClient;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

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
        let (socket, mut peer) = tokio::io::duplex(64 * 1024);
        peer.write_all(line.as_bytes()).await.unwrap();
        peer.shutdown().await.unwrap();
        JsonRpcServer::new(server).serve(socket).await;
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

    fn build_snapshot_request(method: &str) -> String {
        let params = r#"{"name":"clean"}"#;
        format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{method}\",\"params\":{params}}}\n")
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
            (
                build_snapshot_request("create-snapshot"),
                r#""blockdev-snapshot-internal-sync","arguments":{"device":"disk0","name":"clean"}"#,
                "Created snapshot 'clean'",
            ),
            (
                build_snapshot_request("delete-snapshot"),
                r#""blockdev-snapshot-delete-internal-sync","arguments":{"device":"disk0","name":"clean"}"#,
                "Deleted snapshot 'clean'",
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
    async fn test_answers_unknown_methods_and_bad_params_without_qemu() {
        let (system, context) = build_context(QMP_REPLIES);
        let server = VmServer::bind(&context, &build_instance())
            .unwrap()
            .unwrap();
        let lines = [
            r#"{"jsonrpc":"2.0","id":7,"method":"jump","params":{"x":1}}"#,
            r#"{"jsonrpc":"2.0","id":8,"method":"add-port-forward","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"stop","params":{"x":1}}"#,
            r#"{"jsonrpc":"2.0","id":10,"method":"get-api-version"}"#,
            r#"{"jsonrpc":"2.0","id":11,"method":"create-snapshot","params":{"name":"a/b"}}"#,
        ];

        let reply = ask(&server, &format!("{}\n", lines.join("\n"))).await;

        let replies: Vec<&str> = reply.lines().collect();
        assert_eq!(replies.len(), 5);
        assert!(replies[0].contains(r#""id":7,"error":{"code":-32601"#));
        assert!(replies[1].contains(r#""id":8,"error":{"code":-32602"#));
        assert!(replies[2].contains(r#""id":9,"error":{"code":-32602"#));
        assert_eq!(replies[3], r#"{"jsonrpc":"2.0","id":10,"result":1}"#);
        assert!(replies[4].contains(r#""id":11,"error":{"code":-32602"#));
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
