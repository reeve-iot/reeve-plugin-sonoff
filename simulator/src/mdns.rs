use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use socket2::{Domain, Protocol, SockRef, Socket, Type};

const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
const SERVICE: [&str; 3] = ["_ewelink", "_tcp", "local"];
const LONGEST_TEXT: usize = 249;

pub struct Announcer {
    socket: UdpSocket,
    host: String,
    port: u16,
}

impl Announcer {
    pub fn open(id: &str, port: u16) -> io::Result<Announcer> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_reuse_port(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, GROUP.port())).into())?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        socket.set_multicast_ttl_v4(255)?;
        for address in addresses() {
            socket.join_multicast_v4(GROUP.ip(), &address)?;
        }
        Ok(Announcer { socket: socket.into(), host: format!("eWeLink_{id}"), port })
    }

    pub fn was_asked(&self) -> bool {
        let mut packet = [0u8; 9000];
        let Ok(length) = self.socket.recv(&mut packet) else { return false };
        let is_question = length > 12 && packet[2] & 0x80 == 0;
        let service = name(&SERVICE);
        is_question && packet[..length].windows(service.len()).any(|window| window == service)
    }

    pub fn announce(&self, text: &[(String, String)]) {
        for address in addresses() {
            let _ = SockRef::from(&self.socket).set_multicast_if_v4(&address);
            let _ = self.socket.send_to(&self.packet(text, address), GROUP);
        }
    }

    fn packet(&self, text: &[(String, String)], address: Ipv4Addr) -> Vec<u8> {
        let instance = name(&[self.host.as_str(), SERVICE[0], SERVICE[1], SERVICE[2]]);
        let host = name(&[self.host.as_str(), "local"]);
        let service = [&[0, 0, 0, 0], self.port.to_be_bytes().as_slice(), host.as_slice()].concat();
        [
            vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0],
            record(&name(&SERVICE), 12, 1, &instance),
            record(&instance, 33, 0x8001, &service),
            record(&instance, 16, 0x8001, &strings(text)),
            record(&host, 1, 0x8001, &address.octets()),
        ]
        .concat()
    }
}

fn addresses() -> Vec<Ipv4Addr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    interfaces
        .iter()
        .filter_map(|interface| if let IpAddr::V4(address) = interface.ip() { Some(address) } else { None })
        .collect()
}

fn name(labels: &[&str]) -> Vec<u8> {
    let mut bytes: Vec<u8> = labels.iter().flat_map(|label| [&[label.len() as u8], label.as_bytes()].concat()).collect();
    bytes.push(0);
    bytes
}

fn record(name: &[u8], kind: u16, class: u16, data: &[u8]) -> Vec<u8> {
    [name, &kind.to_be_bytes(), &class.to_be_bytes(), &120u32.to_be_bytes(), &(data.len() as u16).to_be_bytes(), data].concat()
}

fn strings(text: &[(String, String)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, value) in text {
        for (part, chunk) in value.as_bytes().chunks(LONGEST_TEXT).enumerate() {
            let label = if name == "data" { format!("data{}=", part + 1) } else { format!("{name}=") };
            bytes.push((label.len() + chunk.len()) as u8);
            bytes.extend_from_slice(label.as_bytes());
            bytes.extend_from_slice(chunk);
        }
    }
    bytes
}
