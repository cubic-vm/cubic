use crate::error::{Error, Result};
use crate::models::{Environment, Instance};
use crate::platform::System;
use crate::qemu::QemuMonitorClient;
use crate::vm::VmState;
use crate::vm::vm_message::{METHOD_NOT_FOUND, VmMessage, VmMethod};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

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
            monitor: QemuMonitorClient::new(system.clone(), env, instance),
            system,
            name: instance.name.clone(),
            socket: env.get_api_socket(&instance.name),
        }
    }

    pub fn is_running(&self) -> bool {
        self.system.connect_socket(&self.socket, None).is_ok() || self.monitor.is_running()
    }

    pub fn get_state(&self) -> VmState {
        match self.call(VmMethod::GetState) {
            Ok(state) => serde_json::from_value(state).unwrap_or(VmState::Running),
            Err(Error::InstanceNotRunning(_)) => VmState::Stopped,
            Err(_) => VmState::Running,
        }
    }

    pub fn stop(&mut self) -> Result<()> {
        match self.call(VmMethod::Stop) {
            Err(Error::InstanceNeedsRestart(_)) => self.monitor.stop(),
            Err(Error::InstanceNotRunning(_)) => Ok(()),
            result => result.map(|_| ()),
        }
    }

    pub fn quit(&mut self) -> Result<()> {
        match self.call(VmMethod::Quit) {
            Err(Error::InstanceNeedsRestart(_)) => self.monitor.quit(),
            Err(Error::InstanceNotRunning(_)) => Ok(()),
            result => result.map(|_| ()),
        }
    }

    fn call(&self, method: VmMethod) -> Result<Value> {
        let socket = match self.system.connect_socket(&self.socket, Some(API_TIMEOUT)) {
            Ok(socket) => socket,
            Err(_) if self.monitor.is_running() => {
                return Err(Error::InstanceNeedsRestart(self.name.clone()));
            }
            Err(_) => return Err(Error::InstanceNotRunning(self.name.clone())),
        };
        let mut stream = BufReader::new(socket);
        let mut request = serde_json::to_string(&VmMessage::build_request(method))?;
        request.push('\n');
        stream.get_mut().write_all(request.as_bytes())?;
        stream.get_mut().flush()?;

        let mut line = String::new();
        stream.read_line(&mut line)?;
        match serde_json::from_str(&line)? {
            VmMessage::Result { result, .. } => Ok(result),
            VmMessage::Error { error, .. } if error.code == METHOD_NOT_FOUND => {
                Err(Error::InstanceNeedsRestart(self.name.clone()))
            }
            VmMessage::Error { error, .. } => Err(Error::VmRequestFailed(error.message)),
            VmMessage::Request { .. } => Err(Error::VmRequestFailed("Invalid reply".to_string())),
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

    #[test]
    fn test_get_state_reads_the_state_from_the_reply() {
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":\"stopping\"}\n";
        let client = build_client(&build_system(Some(reply)));

        assert_eq!(client.get_state(), VmState::Stopping);
    }

    #[test]
    fn test_unknown_method_asks_for_a_restart() {
        let reply = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32601,\"message\":\"Method not found\"}}\n";
        let client = build_client(&build_system(Some(reply)));

        let result = client.call(VmMethod::GetState);

        assert!(matches!(result, Err(Error::InstanceNeedsRestart(name)) if name == "test"));
    }

    #[test]
    fn test_instance_without_api_socket_needs_a_restart_but_stops_over_the_monitor() {
        let system = build_system(None);
        let mut client = build_client(&system);

        assert!(client.is_running());
        assert!(matches!(
            client.call(VmMethod::GetState),
            Err(Error::InstanceNeedsRestart(_))
        ));
        client.stop().unwrap();
        assert!(get_qmp_output(&system).ends_with(r#"{"id":"1","execute":"system_powerdown"}"#));
    }

    #[test]
    fn test_stop_returns_an_api_error_without_the_monitor() {
        let reply =
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32000,\"message\":\"busy\"}}\n";
        let system = build_system(Some(reply));

        let result = build_client(&system).stop();

        assert!(matches!(result, Err(Error::VmRequestFailed(message)) if message == "busy"));
        assert!(get_qmp_output(&system).is_empty());
    }
}
