use crate::error::{Error, Result};
use crate::models::{Environment, Instance, PortForward};
use crate::platform::System;
use crate::qemu::QemuMonitorClient;
use crate::vm::vm_message::{API_VERSION, METHOD_NOT_FOUND, VmMessage, VmMethod};
use crate::vm::{VmPort, VmState};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const API_TIMEOUT: Duration = Duration::from_secs(5);

// Older instances have no API socket, and QEMU can outlive its
// supervisor, so a live monitor alone needs a restart
pub struct VmClient {
    system: Arc<dyn System>,
    name: String,
    socket: PathBuf,
    monitor: QemuMonitorClient,
}

impl VmClient {
    pub fn new(system: Arc<dyn System>, env: &Environment, instance: &Instance) -> Self {
        VmClient {
            monitor: QemuMonitorClient::new(
                system.clone(),
                env.get_monitor_socket(&instance.name),
                instance,
            ),
            system,
            name: instance.name.clone(),
            socket: env.get_api_socket(&instance.name),
        }
    }

    pub fn is_running(&self) -> bool {
        self.system.connect_socket(&self.socket).is_ok() || self.monitor.is_running()
    }

    pub async fn get_state(&self) -> VmState {
        match self.call(VmMethod::GetState).await {
            Ok(state) => serde_json::from_value(state).unwrap_or(VmState::Running),
            Err(Error::InstanceNotRunning(_)) => VmState::Stopped,
            Err(_) => VmState::Running,
        }
    }

    pub async fn stop(&mut self) -> Result<()> {
        match self.call(VmMethod::Stop).await {
            Err(Error::InstanceNeedsRestart(_)) => self.monitor.stop().await,
            Err(Error::InstanceNotRunning(_)) => Ok(()),
            result => result.map(|_| ()),
        }
    }

    pub async fn quit(&mut self) -> Result<()> {
        match self.call(VmMethod::Quit).await {
            Err(Error::InstanceNeedsRestart(_)) => self.monitor.quit().await,
            Err(Error::InstanceNotRunning(_)) => Ok(()),
            result => result.map(|_| ()),
        }
    }

    pub async fn add_port_forward(&self, fwd: &PortForward) -> Result<()> {
        let method = VmMethod::AddPortForward(VmPort::build(fwd));
        self.change_port_forward(method, fwd).await
    }

    pub async fn remove_port_forward(&self, fwd: &PortForward) -> Result<()> {
        let method = VmMethod::RemovePortForward(VmPort::build(fwd));
        self.change_port_forward(method, fwd).await
    }

    async fn change_port_forward(&self, method: VmMethod, fwd: &PortForward) -> Result<()> {
        let result = async {
            self.check_api_version().await?;
            self.call(method).await
        };
        match result.await {
            Err(Error::VmRequestFailed(name, reason)) => {
                Err(Error::PortForwardFailed(name, fwd.to_string(), reason))
            }
            result => result.map(|_| ()),
        }
    }

    async fn check_api_version(&self) -> Result<()> {
        match self.call(VmMethod::GetApiVersion).await?.as_u64() {
            Some(API_VERSION) => Ok(()),
            _ => Err(Error::InstanceNeedsRestart(self.name.clone())),
        }
    }

    async fn call(&self, method: VmMethod) -> Result<Value> {
        let socket = match self.system.connect_socket(&self.socket) {
            Ok(socket) => socket,
            Err(_) if self.monitor.is_running() => {
                return Err(Error::InstanceNeedsRestart(self.name.clone()));
            }
            Err(_) => return Err(Error::InstanceNotRunning(self.name.clone())),
        };
        let mut stream = BufReader::new(socket);
        let mut request = serde_json::to_string(&VmMessage::build_request(method)?)?;
        request.push('\n');
        let mut line = String::new();
        let exchange = async {
            stream.get_mut().write_all(request.as_bytes()).await?;
            stream.read_line(&mut line).await
        };
        tokio::time::timeout(API_TIMEOUT, exchange)
            .await
            .map_err(|_| Error::VmRequestTimeout(self.name.clone()))?
            .map_err(|error| Error::VmRequestFailed(self.name.clone(), error.to_string()))?;
        let message: VmMessage = serde_json::from_str(&line)
            .map_err(|error| Error::VmInvalidReply(self.name.clone(), error.to_string()))?;
        match message {
            VmMessage::Result { result, .. } => Ok(result),
            VmMessage::Error { error, .. } if error.code == METHOD_NOT_FOUND => {
                Err(Error::InstanceNeedsRestart(self.name.clone()))
            }
            VmMessage::Error { error, .. } => {
                Err(Error::VmRequestFailed(self.name.clone(), error.message))
            }
            VmMessage::Request { .. } => {
                let reason = "unexpected request".to_string();
                Err(Error::VmInvalidReply(self.name.clone(), reason))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::QMP_REPLIES;
    use crate::platform::SystemMock;

    fn build_client(system: &Arc<SystemMock>) -> VmClient {
        let instance = Instance {
            name: "test".to_string(),
            ..Instance::default()
        };
        VmClient::new(system.clone(), &Environment::default(), &instance)
    }

    fn build_system(api_reply: Option<&[u8]>) -> Arc<SystemMock> {
        let env = Environment::default();
        let system = SystemMock::new().add_socket(env.get_monitor_socket("test"), QMP_REPLIES);
        match api_reply {
            Some(reply) => Arc::new(system.add_socket(env.get_api_socket("test"), reply)),
            None => Arc::new(system),
        }
    }

    fn get_qmp_output(system: &SystemMock) -> String {
        system.get_socket_output(Environment::default().get_monitor_socket("test"))
    }

    #[tokio::test]
    async fn test_get_state_reads_the_state_from_the_reply() {
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"stopping\"}\n";
        let client = build_client(&build_system(Some(reply)));

        assert_eq!(client.get_state().await, VmState::Stopping);
    }

    #[tokio::test]
    async fn test_other_api_version_or_unknown_method_asks_for_a_restart() {
        let other_version = "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":2}\n";
        let unknown =
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32601,\"message\":\"x\"}}\n";
        for reply in [other_version, unknown] {
            let client = build_client(&build_system(Some(reply.as_bytes())));

            let result = client.add_port_forward(&"8080:80".parse().unwrap()).await;

            assert!(matches!(result, Err(Error::InstanceNeedsRestart(name)) if name == "test"));
        }
    }

    #[tokio::test]
    async fn test_instance_without_api_socket_needs_a_restart_but_stops_over_the_monitor() {
        let system = build_system(None);
        let mut client = build_client(&system);

        assert!(client.is_running());
        assert!(matches!(
            client.call(VmMethod::GetState).await,
            Err(Error::InstanceNeedsRestart(_))
        ));
        client.stop().await.unwrap();
        assert!(get_qmp_output(&system).ends_with(r#"{"id":"1","execute":"system_powerdown"}"#));
    }

    #[tokio::test]
    async fn test_api_errors_reach_the_caller_without_the_monitor() {
        let reply =
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32000,\"message\":\"busy\"}}\n";
        let system = build_system(Some(reply));

        let result = build_client(&system).stop().await;

        assert!(matches!(result, Err(Error::VmRequestFailed(_, reason)) if reason == "busy"));
        assert!(get_qmp_output(&system).is_empty());
        let request = system.get_socket_output(Environment::default().get_api_socket("test"));
        let expected = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"stop\"}\n";
        assert_eq!(request, expected);

        let fwd = "8080:80".parse().unwrap();
        let result = build_client(&system).add_port_forward(&fwd).await;
        assert!(
            matches!(result, Err(Error::PortForwardFailed(_, rule, reason))
            if rule == fwd.to_string() && reason == "busy")
        );
    }
}
