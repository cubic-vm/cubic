use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt::{Display, Error, Formatter};
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::str::FromStr;

const FORMAT_ERROR: &str = "Must comply with format: [host_ip:][host_port:]guest_port[/(udp|tcp)] (e.g. -p 8000, -p 8000:80 or -p 127.0.0.1:5353:53/udp)";
const QEMU_FORMAT_ERROR: &str = "Must comply with format: [tcp|udp]:[hostaddr]:hostport-[guestaddr]:guestport (e.g. ::8000-:80 or -p tcp:127.0.0.1:9000-:90)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Udp,
    Tcp,
}

impl FromStr for Protocol {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "udp" => Ok(Protocol::Udp),
            "tcp" => Ok(Protocol::Tcp),
            _ => Err(FORMAT_ERROR.to_string()),
        }
    }
}

impl Display for Protocol {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), Error> {
        write!(
            f,
            "{}",
            match self {
                Protocol::Udp => "udp",
                Protocol::Tcp => "tcp",
            },
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortForward {
    host_ip: IpAddr,
    host_port: u16,
    guest_port: u16,
    protocol: Protocol,
}

impl PortForward {
    pub fn new(host_ip: IpAddr, host_port: u16, guest_port: u16, protocol: Protocol) -> Self {
        Self {
            host_ip,
            host_port,
            guest_port,
            protocol,
        }
    }

    pub fn get_host_ip(&self) -> IpAddr {
        self.host_ip
    }

    pub fn get_host_port(&self) -> u16 {
        self.host_port
    }

    pub fn get_guest_port(&self) -> u16 {
        self.guest_port
    }

    pub fn get_protocol(&self) -> Protocol {
        self.protocol
    }

    fn from_value(
        protocol: Option<&str>,
        host_ip: Option<&str>,
        host_port: &str,
        guest_port: &str,
    ) -> Result<Self, ()> {
        Ok(Self::new(
            if let Some(ip) = host_ip {
                ip.parse::<IpAddr>().map_err(|_| ())?
            } else {
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            },
            host_port.parse::<u16>().map_err(|_| ())?,
            guest_port.parse::<u16>().map_err(|_| ())?,
            if let Some(protocol) = protocol {
                protocol.parse().map_err(|_| ())?
            } else {
                Protocol::Tcp
            },
        ))
    }

    pub fn from_qemu(value: &str) -> Result<Self, String> {
        let (host, guest_port) = value.split_once("-:").ok_or(QEMU_FORMAT_ERROR)?;
        let (protocol, host) = host.split_once(':').ok_or(QEMU_FORMAT_ERROR)?;
        let (host_ip, host_port) = host.rsplit_once(':').ok_or(QEMU_FORMAT_ERROR)?;

        let protocol = Some(protocol).filter(|protocol| !protocol.is_empty());
        let host_ip = Some(host_ip).filter(|host_ip| !host_ip.is_empty());
        Self::from_value(protocol, host_ip, host_port, guest_port)
            .map_err(|_| QEMU_FORMAT_ERROR.to_string())
    }

    pub fn to_qemu(&self) -> String {
        format!(
            "{}:{}:{}-:{}",
            self.protocol, self.host_ip, self.host_port, self.guest_port
        )
    }
}

impl Display for PortForward {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), Error> {
        write!(
            f,
            "{}:{}:{}/{}",
            self.host_ip, self.host_port, self.guest_port, self.protocol,
        )
    }
}

impl FromStr for PortForward {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (address, protocol) = match value.split_once('/') {
            Some((address, protocol)) => (address, Some(protocol)),
            None => (value, None),
        };
        let mut parts = address.rsplitn(3, ':');
        let guest_port = parts.next().ok_or(FORMAT_ERROR)?;
        let (host_ip, host_port) = match (parts.next(), parts.next()) {
            (None, _) => (None, guest_port),
            (Some(host_port), Some(host_ip)) => (Some(host_ip), host_port),
            (Some(host_ip), None) if host_ip.parse::<IpAddr>().is_ok() => {
                (Some(host_ip), guest_port)
            }
            (Some(host_port), None) => (None, host_port),
        };

        Self::from_value(protocol, host_ip, host_port, guest_port)
            .map_err(|_| FORMAT_ERROR.to_string())
    }
}

impl Serialize for PortForward {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_qemu())
    }
}

impl<'de> Deserialize<'de> for PortForward {
    fn deserialize<D>(deserializer: D) -> Result<PortForward, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::from_qemu(&value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_forward(ip: [u8; 4], host: u16, guest: u16, protocol: Protocol) -> PortForward {
        PortForward::new(IpAddr::V4(Ipv4Addr::from(ip)), host, guest, protocol)
    }

    fn parse(input: &str) -> String {
        input.parse::<PortForward>().unwrap().to_string()
    }

    fn parse_qemu(input: &str) -> String {
        PortForward::from_qemu(input).unwrap().to_string()
    }

    // The parse tests below read their result back through `to_string`,
    // which this test pins.
    #[test]
    fn test_render_a_forward() {
        let local = build_forward([127, 0, 0, 1], 1000, 10, Protocol::Tcp);
        assert_eq!(local.to_string(), "127.0.0.1:1000:10/tcp");
        assert_eq!(local.to_qemu(), "tcp:127.0.0.1:1000-:10");

        let udp = build_forward([127, 0, 0, 1], 3000, 30, Protocol::Udp);
        assert_eq!(udp.to_string(), "127.0.0.1:3000:30/udp");
        assert_eq!(udp.to_qemu(), "udp:127.0.0.1:3000-:30");

        let any = build_forward([0, 0, 0, 0], 5000, 50, Protocol::Udp);
        assert_eq!(any.to_string(), "0.0.0.0:5000:50/udp");
        assert_eq!(any.to_qemu(), "udp:0.0.0.0:5000-:50");

        let lan = build_forward([192, 168, 0, 1], 6000, 60, Protocol::Tcp);
        assert_eq!(lan.to_string(), "192.168.0.1:6000:60/tcp");
        assert_eq!(lan.to_qemu(), "tcp:192.168.0.1:6000-:60");
    }

    #[test]
    fn test_parse_a_forward() {
        assert_eq!(parse("1000:10"), "127.0.0.1:1000:10/tcp");
        assert_eq!(parse("127.0.0.1:2000:20"), "127.0.0.1:2000:20/tcp");
        assert_eq!(parse("3000:30/udp"), "127.0.0.1:3000:30/udp");
        assert_eq!(parse("4000:40/tcp"), "127.0.0.1:4000:40/tcp");
        assert_eq!(parse("0.0.0.0:5000:50/udp"), "0.0.0.0:5000:50/udp");
        assert_eq!(parse("192.168.0.1:6000:60/tcp"), "192.168.0.1:6000:60/tcp");
        assert_eq!(parse("::1:7000:70"), "::1:7000:70/tcp");
        assert_eq!(parse("8000"), "127.0.0.1:8000:8000/tcp");
        assert_eq!(parse("5353/udp"), "127.0.0.1:5353:5353/udp");
        assert_eq!(parse("0.0.0.0:8000"), "0.0.0.0:8000:8000/tcp");
        assert_eq!(parse("127.0.0.1:9000/tcp"), "127.0.0.1:9000:9000/tcp");
    }

    #[test]
    fn test_parse_a_qemu_forward() {
        assert_eq!(parse_qemu("::1000-:10"), "127.0.0.1:1000:10/tcp");
        assert_eq!(parse_qemu(":127.0.0.1:2000-:20"), "127.0.0.1:2000:20/tcp");
        assert_eq!(parse_qemu("udp::3000-:30"), "127.0.0.1:3000:30/udp");
        assert_eq!(parse_qemu("tcp::4000-:40"), "127.0.0.1:4000:40/tcp");
        assert_eq!(parse_qemu("udp:0.0.0.0:5000-:50"), "0.0.0.0:5000:50/udp");
        let rule = parse_qemu("tcp:192.168.0.1:6000-:60");
        assert_eq!(rule, "192.168.0.1:6000:60/tcp");
    }

    #[test]
    fn test_reject_an_invalid_forward() {
        assert!("abc".parse::<PortForward>().is_err());
        assert!("99999:80".parse::<PortForward>().is_err());
        assert!("999.0.0.1:8000:80".parse::<PortForward>().is_err());
        assert!("99999".parse::<PortForward>().is_err());
        assert!("".parse::<PortForward>().is_err());
        assert!("/udp".parse::<PortForward>().is_err());
        assert!("999.0.0.1:80".parse::<PortForward>().is_err());
        assert!(PortForward::from_qemu("garbage").is_err());
        assert!(PortForward::from_qemu("tcp:127.0.0.1:8000-:99999").is_err());
        assert!(Protocol::from_str("sctp").is_err());
    }

    #[test]
    fn test_serde_round_trip_uses_qemu_format() {
        let forward = build_forward([127, 0, 0, 1], 8000, 80, Protocol::Tcp);

        let serialized = serde_json::to_string(&forward).unwrap();
        assert_eq!(serialized, "\"tcp:127.0.0.1:8000-:80\"");

        let deserialized: PortForward = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized, forward);
    }

    #[test]
    fn test_deserialize_rejects_invalid_forward() {
        assert!(serde_json::from_str::<PortForward>("\"garbage\"").is_err());
    }
}
