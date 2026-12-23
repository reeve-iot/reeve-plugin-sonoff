use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use simple_dns::{CLASS, Name, Packet, Question, TYPE};
use socket2::{Domain, Protocol, Socket, Type};

use crate::announcement::{Announcement, SERVICE};

const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const PORT: u16 = 5353;
const READ_TIMEOUT: Duration = Duration::from_millis(250);

pub(crate) struct Discovery {
    socket: UdpSocket,
}

impl Discovery {
    pub fn open() -> io::Result<Discovery> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        socket.set_reuse_port(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
        socket.set_read_timeout(Some(READ_TIMEOUT))?;
        socket.set_multicast_ttl_v4(255)?;
        let discovery = Discovery { socket: socket.into() };
        discovery.ask()?;
        Ok(discovery)
    }

    pub fn ask(&self) -> io::Result<()> {
        let mut query = Packet::new_query(0);
        query.questions.push(Question::new(Name::new_unchecked(SERVICE), TYPE::PTR.into(), CLASS::IN.into(), false));
        let query = query.build_bytes_vec().map_err(io::Error::other)?;

        let socket = socket2::SockRef::from(&self.socket);
        let mut failure = io::Error::from(io::ErrorKind::NetworkUnreachable);
        let mut asked = false;
        for interface in if_addrs::get_if_addrs()? {
            let IpAddr::V4(address) = interface.ip() else { continue };
            let _ = socket.join_multicast_v4(&GROUP, &address);
            let sent =
                socket.set_multicast_if_v4(&address).and_then(|()| self.socket.send_to(&query, SocketAddrV4::new(GROUP, PORT)));
            match sent {
                Ok(_) => asked = true,
                Err(error) => failure = error,
            }
        }
        if asked { Ok(()) } else { Err(failure) }
    }

    pub fn receive(&self) -> io::Result<Vec<Announcement>> {
        let mut buffer = [0u8; 9000];
        match self.socket.recv_from(&mut buffer) {
            Ok((length, SocketAddr::V4(sender))) => Ok(Announcement::parse(&buffer[..length], *sender.ip())),
            Ok(_) => Ok(Vec::new()),
            Err(error)
                if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) =>
            {
                Ok(Vec::new())
            }
            Err(error) => Err(error),
        }
    }
}
