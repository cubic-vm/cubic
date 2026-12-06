use crate::models::{PortForward, Protocol};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct VmPort {
    pub protocol: Protocol,
    pub host_ip: IpAddr,
    pub host_port: u16,
    pub guest_port: u16,
}

impl VmPort {
    pub fn build(fwd: &PortForward) -> Self {
        Self {
            protocol: fwd.get_protocol(),
            host_ip: fwd.get_host_ip(),
            host_port: fwd.get_host_port(),
            guest_port: fwd.get_guest_port(),
        }
    }

    pub fn get_port_forward(&self) -> PortForward {
        PortForward::new(self.host_ip, self.host_port, self.guest_port, self.protocol)
    }
}
