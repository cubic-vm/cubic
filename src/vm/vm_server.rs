use crate::commands::Context;
use crate::error::{Error, Result};
use crate::models::Instance;
use crate::platform::{AsyncSocket, Listener};
use crate::qemu::QemuMonitorClient;
use crate::vm::VmState;
use crate::vm::vm_message::{
    API_VERSION, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR, VmMessage, VmMethod,
};
use serde_json::Value;
use std::cell::Cell;
use std::convert::Infallible;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const ACCEPT_INTERVAL: Duration = Duration::from_millis(50);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(5);
const SERVER_ERROR: i64 = -32000;

pub struct VmServer<'a> {
    context: &'a Context,
    instance: Instance,
    path: PathBuf,
    listener: Box<dyn Listener>,
    state: Cell<VmState>,
}

impl<'a> VmServer<'a> {
    pub fn bind(context: &'a Context, instance: &Instance) -> Result<Self> {
        let system = context.get_system();
        let path = context.get_env().get_api_socket(&instance.name);
        if system.connect_socket(&path).is_ok() {
            return Err(Error::InstanceNotStopped(instance.name.clone()));
        }
        system.remove_file(&path).ok();
        let listener = system.bind_socket(&path)?;
        Ok(VmServer {
            context,
            instance: instance.clone(),
            path,
            listener,
            state: Cell::new(VmState::Starting),
        })
    }

    // A fresh monitor per use keeps the single QMP client slot free
    pub async fn run(&self) -> Infallible {
        loop {
            match self.accept_client() {
                Some(socket) => {
                    let mut monitor = self.context.get_monitor(&self.instance);
                    self.handle_client(socket, &mut monitor).await;
                }
                None => tokio::time::sleep(ACCEPT_INTERVAL).await,
            }
        }
    }

    fn accept_client(&self) -> Option<Box<dyn AsyncSocket>> {
        self.listener.accept().ok()
    }

    async fn handle_client(&self, socket: Box<dyn AsyncSocket>, monitor: &mut QemuMonitorClient) {
        let mut client = BufReader::new(socket);
        let mut line = String::new();
        let read = tokio::time::timeout(CLIENT_TIMEOUT, client.read_line(&mut line)).await;
        if !matches!(read, Ok(Ok(1..))) {
            return;
        }
        let response = match serde_json::from_str(&line) {
            Ok(VmMessage::Request { method, .. }) => self.answer_request(method, monitor).await,
            Ok(_) => VmMessage::build_error(INVALID_REQUEST, "Invalid Request"),
            Err(_) => VmMessage::build_error(PARSE_ERROR, "Parse error"),
        };
        if let Ok(mut reply) = serde_json::to_string(&response) {
            reply.push('\n');
            client.get_mut().write_all(reply.as_bytes()).await.ok();
        }
    }

    async fn answer_request(&self, method: VmMethod, monitor: &mut QemuMonitorClient) -> VmMessage {
        let result = match method {
            VmMethod::GetApiVersion => Ok(API_VERSION.into()),
            VmMethod::Stop => self.stop(monitor).await,
            VmMethod::Quit => self.quit(monitor).await,
            VmMethod::GetState => serde_json::to_value(self.state.get()).map_err(Into::into),
            VmMethod::Unknown => {
                return VmMessage::build_error(METHOD_NOT_FOUND, "Method not found");
            }
        };
        match result {
            Ok(value) => VmMessage::build_result(value),
            Err(e) => VmMessage::build_error(SERVER_ERROR, &e.to_string()),
        }
    }

    async fn stop(&self, monitor: &mut QemuMonitorClient) -> Result<Value> {
        monitor.stop().await?;
        self.state.set(VmState::Stopping);
        Ok(Value::Null)
    }

    async fn quit(&self, monitor: &mut QemuMonitorClient) -> Result<Value> {
        monitor.quit().await?;
        self.state.set(VmState::Stopping);
        Ok(Value::Null)
    }

    pub fn set_running(&self) {
        if self.state.get() == VmState::Starting {
            self.state.set(VmState::Running);
            let name = &self.instance.name;
            let console = self.context.get_console();
            console.info(&format!("Started VM instance '{name}'"));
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
    use crate::platform::{FileSystem, Network, SystemMock};
    use crate::vm::VmClient;
    use std::path::Path;
    use std::sync::Arc;

    const CLIENT_SOCKET: &str = "/client.sock";

    fn build_instance() -> Instance {
        Instance {
            name: "test".to_string(),
            ..Instance::default()
        }
    }

    #[test]
    fn test_bind_fails_while_a_vm_answers() {
        let path = Environment::default().get_api_socket("test");
        let context = ContextBuilder::new(SystemMock::new().add_socket(path, b"")).build();

        let result = VmServer::bind(&context, &build_instance());

        assert!(matches!(result, Err(Error::InstanceNotStopped(name)) if name == "test"));
    }

    #[test]
    fn test_bind_replaces_a_leftover_socket_file() {
        let env = Environment::default();
        let path = env.get_api_socket("test");
        let builder = ContextBuilder::new(SystemMock::new().add_file(&path, b""));
        let system = Arc::clone(builder.get_system());
        let context = builder.build();

        let _server = VmServer::bind(&context, &build_instance()).unwrap();

        assert!(!system.exists_path(&path));
        assert!(VmClient::new(system, &env, &build_instance()).is_running());
    }

    async fn ask(server: &VmServer<'_>, monitor: &mut QemuMonitorClient, line: &str) -> String {
        let system = SystemMock::new().add_socket(CLIENT_SOCKET, line.as_bytes());
        let path = Path::new(CLIENT_SOCKET);
        let socket = system.connect_socket(path).unwrap();
        server.handle_client(socket, monitor).await;
        system.get_socket_output(CLIENT_SOCKET)
    }

    fn build_monitor(system: SystemMock) -> (Arc<SystemMock>, QemuMonitorClient) {
        let system = Arc::new(system);
        let env = Environment::default();
        let monitor = QemuMonitorClient::new(system.clone(), &env, &build_instance());
        (system, monitor)
    }

    fn build_running_monitor() -> (Arc<SystemMock>, QemuMonitorClient) {
        let path = Environment::default().get_monitor_socket("test");
        build_monitor(SystemMock::new().add_socket(path, QMP_REPLIES))
    }

    async fn send_line(line: &str) -> (String, String) {
        let context = ContextBuilder::new(SystemMock::new()).build();
        let server = VmServer::bind(&context, &build_instance()).unwrap();
        let (qemu, mut monitor) = build_running_monitor();

        let reply = ask(&server, &mut monitor, line).await;

        let qmp = qemu.get_socket_output(Environment::default().get_monitor_socket("test"));
        (reply, qmp)
    }

    fn build_request(method: &str) -> String {
        format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{method}\"}}\n")
    }

    #[tokio::test]
    async fn test_stop_and_quit_reach_qemu_and_reply() {
        for (method, command) in [("stop", "system_powerdown"), ("quit", "quit")] {
            let (reply, qmp) = send_line(&build_request(method)).await;

            assert_eq!(reply, "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":null}\n");
            assert!(qmp.ends_with(&format!(r#"{{"id":"1","execute":"{command}"}}"#)));
        }
    }

    #[tokio::test]
    async fn test_get_api_version_replies_with_the_api_version() {
        let (reply, qmp) = send_line(&build_request("get-api-version")).await;

        assert_eq!(reply, "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":1}\n");
        assert!(qmp.is_empty());
    }

    #[tokio::test]
    async fn test_unknown_method_is_rejected_without_touching_qemu() {
        let (reply, qmp) = send_line(&build_request("jump")).await;

        assert!(reply.contains(r#""error":{"code":-32601"#));
        assert!(qmp.is_empty());
    }

    #[tokio::test]
    async fn test_malformed_line_gets_a_parse_error() {
        let (reply, _) = send_line("not json\n").await;

        assert!(reply.contains(r#""error":{"code":-32700"#));
    }

    #[tokio::test]
    async fn test_get_state_follows_the_lifecycle() {
        let builder = ContextBuilder::new(SystemMock::new());
        let system = Arc::clone(builder.get_system());
        let context = builder.build();
        let server = VmServer::bind(&context, &build_instance()).unwrap();
        let get_state = build_request("get-state");
        let (_, mut monitor) = build_running_monitor();

        let reply = ask(&server, &mut monitor, &get_state).await;
        assert!(reply.contains(r#""result":"starting""#));

        server.set_running();
        let reply = ask(&server, &mut monitor, &get_state).await;
        assert!(reply.contains(r#""result":"running""#));
        assert_eq!(system.get_output(), "info: Started VM instance 'test'\n");

        ask(&server, &mut monitor, &build_request("stop")).await;
        server.set_running();
        let reply = ask(&server, &mut monitor, &get_state).await;
        assert!(reply.contains(r#""result":"stopping""#));
    }

    #[tokio::test(start_paused = true)]
    async fn test_silent_client_is_dropped_after_the_timeout() {
        let context = ContextBuilder::new(SystemMock::new()).build();
        let server = VmServer::bind(&context, &build_instance()).unwrap();
        let (_, mut monitor) = build_running_monitor();

        let ask = ask(&server, &mut monitor, "");
        let reply = tokio::time::timeout(CLIENT_TIMEOUT * 2, ask).await;

        assert_eq!(reply.unwrap(), "");
    }
}
