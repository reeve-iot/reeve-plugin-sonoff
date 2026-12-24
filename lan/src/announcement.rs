use std::collections::HashMap;
use std::net::Ipv4Addr;

use serde_json::Value;
use simple_dns::{Packet, ResourceRecord, rdata::RData};

use crate::cipher::Body;

pub(crate) const SERVICE: &str = "_ewelink._tcp.local";
pub(crate) const DEFAULT_PORT: u16 = 8081;
const LONGEST_ID: usize = 20;

pub fn is_device_id(text: &str) -> bool {
    (1..=LONGEST_ID).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Announcement {
    pub id: String,
    pub device_type: String,
    pub sequence: String,
    pub address: String,
    pub(crate) body: Body,
}

impl Announcement {
    pub fn parse(packet: &[u8], sender: Ipv4Addr) -> Vec<Announcement> {
        if sender.is_loopback() || sender.is_multicast() || sender.is_unspecified() || sender.is_broadcast() {
            return Vec::new();
        }
        let Ok(packet) = Packet::parse(packet) else { return Vec::new() };
        let records: Vec<_> = packet.answers.iter().chain(&packet.additional_records).collect();
        records.iter().filter_map(|record| Self::read(record, &records, sender)).collect()
    }

    pub fn encrypted(&self) -> bool {
        matches!(self.body, Body::Encrypted { .. })
    }

    fn read(record: &ResourceRecord, records: &[&ResourceRecord], sender: Ipv4Addr) -> Option<Announcement> {
        let RData::TXT(text) = &record.rdata else { return None };
        if !record.name.to_string().to_ascii_lowercase().ends_with(SERVICE) {
            return None;
        }

        let mut text: HashMap<String, String> =
            text.attributes().into_iter().filter_map(|(name, value)| Some((name, value?))).collect();
        let data: String = (1..=4).filter_map(|part| text.remove(&format!("data{part}"))).collect();
        let body = match text.remove("iv") {
            Some(iv) if text.get("encrypt").is_some_and(|encrypt| encrypt == "true") => Body::Encrypted { data, iv },
            _ => Body::Plain(Value::String(data)),
        };
        Some(Announcement {
            id: text.remove("id").filter(|id| is_device_id(id))?,
            device_type: text.remove("type").unwrap_or_default(),
            sequence: text.remove("seq").unwrap_or_default(),
            address: format!("{sender}:{}", port(record, records)),
            body,
        })
    }
}

fn port(record: &ResourceRecord, records: &[&ResourceRecord]) -> u16 {
    let port = records.iter().find_map(|other| match &other.rdata {
        RData::SRV(service) if other.name == record.name => Some(service.port),
        _ => None,
    });
    port.unwrap_or(DEFAULT_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use simple_dns::rdata::{A, SRV, TXT};
    use simple_dns::{CLASS, Name};

    const INSTANCE: &str = "eWeLink_1000abcdef._ewelink._tcp.local";
    const HOST: &str = "eWeLink_1000abcdef.local";
    const SENDER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 7);

    fn packet(records: Vec<(&'static str, RData<'static>)>) -> Vec<u8> {
        let mut packet = Packet::new_reply(0);
        packet.answers = records
            .into_iter()
            .map(|(name, data)| ResourceRecord::new(Name::new_unchecked(name), CLASS::IN, 120, data))
            .collect();
        packet.build_bytes_vec_compressed().unwrap()
    }

    fn text(entries: &[&'static str]) -> RData<'static> {
        RData::TXT(entries.iter().fold(TXT::new(), |text, entry| text.with_string(entry).unwrap()))
    }

    #[test]
    fn reads_a_diy_device_with_its_port_and_split_state() {
        let packet = packet(vec![
            (
                INSTANCE,
                text(&[
                    "txtvers=1",
                    "id=1000abcdef",
                    "type=diy_plug",
                    "apivers=1",
                    "seq=853",
                    "data1={\"switch\":\"o",
                    "data2=ff\",\"rssi\":-70}",
                ]),
            ),
            (INSTANCE, RData::SRV(SRV { priority: 0, weight: 0, port: 8082, target: Name::new_unchecked(HOST) })),
            (HOST, RData::A(A { address: u32::from(Ipv4Addr::new(192, 0, 2, 104)) })),
        ]);

        let found = Announcement::parse(&packet, SENDER);

        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].id.as_str(), found[0].device_type.as_str(), found[0].sequence.as_str()),
            ("1000abcdef", "diy_plug", "853")
        );
        assert_eq!(found[0].address, "192.0.2.7:8082");
        assert_eq!(Value::Object(found[0].body.open(None).unwrap()), json!({"switch": "off", "rssi": -70}));
    }

    #[test]
    fn reads_an_encrypted_device_that_leaves_out_its_port() {
        let packet =
            packet(vec![(INSTANCE, text(&["id=1000abcdef", "type=plug", "encrypt=true", "iv=AAAA==", "seq=1", "data1=BBBB="]))]);

        let found = Announcement::parse(&packet, SENDER);

        assert_eq!(found[0].address, "192.0.2.7:8081");
        assert_eq!(found[0].body, Body::Encrypted { data: "BBBB=".into(), iv: "AAAA==".into() });
    }

    #[test]
    fn a_sender_that_is_no_device_on_the_network_is_not_heard() {
        let packet = packet(vec![(INSTANCE, text(&["id=1000abcdef", "type=plug", "seq=1", "data1={}"]))]);

        assert_eq!(Announcement::parse(&packet, SENDER).len(), 1);
        for sender in [Ipv4Addr::LOCALHOST, Ipv4Addr::UNSPECIFIED, Ipv4Addr::BROADCAST, Ipv4Addr::new(224, 0, 0, 251)] {
            assert!(Announcement::parse(&packet, sender).is_empty(), "{sender}");
        }
    }

    #[test]
    fn an_id_is_short_and_alphanumeric() {
        for id in ["id=", "id=../../x", "id=1000abcdef1000abcdef1000abcdef1000abcdef"] {
            let packet = packet(vec![(INSTANCE, text(&[id, "type=plug", "seq=1", "data1={}"]))]);
            assert!(Announcement::parse(&packet, SENDER).is_empty(), "{id}");
        }
    }

    #[test]
    fn ignores_other_services_and_garbage() {
        let printer = packet(vec![("printer._ipp._tcp.local", text(&["id=1", "data1={}"]))]);
        assert!(Announcement::parse(&printer, SENDER).is_empty());
        assert!(Announcement::parse(b"not a packet", SENDER).is_empty());
    }

    #[test]
    fn no_damaged_packet_stops_the_reader() {
        let whole = packet(vec![
            (
                INSTANCE,
                text(&["id=1000abcdef", "type=plug", "encrypt=true", "iv=AAECAwQFBgcICQoLDA0ODw==", "seq=1", "data1=BBBB"]),
            ),
            (INSTANCE, RData::SRV(SRV { priority: 0, weight: 0, port: 8082, target: Name::new_unchecked(HOST) })),
            (HOST, RData::A(A { address: u32::from(SENDER) })),
        ]);
        let mut random = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = |below: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random as usize % below
        };
        for _ in 0..20_000 {
            let mut damaged = whole.clone();
            for _ in 0..=next(6) {
                let place = next(damaged.len());
                damaged[place] = next(256) as u8;
            }
            damaged.truncate(1 + next(2 * damaged.len()));
            for announcement in Announcement::parse(&damaged, SENDER) {
                let _ = announcement.body.open(Some("key"));
                let _ = announcement.body.open(None);
            }
        }
    }
}
