use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use sonoff_lan::{KnownDevice, is_device_id};

const DEVICES: &str = "devices";
const DEVICE_KEYS: &str = "deviceKeys";
const MASK: &str = "***";
const MOST_CHANNELS: u8 = 4;

#[derive(Debug, Default)]
pub struct Config {
    pub devices: Vec<KnownDevice>,
    pub names: BTreeMap<String, String>,
}

impl Config {
    pub fn read(fields: &BTreeMap<String, String>) -> Result<Config, String> {
        let mut devices = BTreeMap::new();
        let mut names = BTreeMap::new();
        for line in lines(fields, DEVICES) {
            let (device, name) = line.device()?;
            if let Some(name) = name {
                names.insert(device.id.clone(), name);
            }
            if let Some(twice) = devices.insert(device.id.clone(), device) {
                return Err(line.refuse(format!("the device {} is listed twice", twice.id)));
            }
        }
        for line in lines(fields, DEVICE_KEYS) {
            let (id, key) = line.key()?;
            let device = devices.entry(id.clone()).or_insert_with(|| KnownDevice { id, ..KnownDevice::default() });
            if device.key.replace(key).is_some() {
                return Err(line.refuse(format!("the device {} has two keys", device.id)));
            }
        }
        Ok(Config { devices: devices.into_values().collect(), names })
    }
}

struct Line<'a> {
    field: &'static str,
    number: usize,
    parts: Vec<&'a str>,
}

fn lines<'a>(fields: &'a BTreeMap<String, String>, field: &'static str) -> impl Iterator<Item = Line<'a>> {
    let text = fields.get(field).map_or("", String::as_str);
    text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()).map(move |(index, line)| Line {
        field,
        number: index + 1,
        parts: line.split(',').map(str::trim).collect(),
    })
}

impl Line<'_> {
    fn refuse(&self, reason: impl std::fmt::Display) -> String {
        format!("{}, line {}: {reason}.", self.field, self.number)
    }

    fn part(&self, index: usize) -> Option<&str> {
        self.parts.get(index).copied().filter(|part| !part.is_empty())
    }

    fn id(&self) -> Result<String, String> {
        match self.part(0) {
            Some(id) if is_device_id(id) => Ok(id.to_owned()),
            _ => Err(self.refuse("it must start with the device id, for example 1000abcdef")),
        }
    }

    fn device(&self) -> Result<(KnownDevice, Option<String>), String> {
        let id = self.id()?;
        if self.parts.len() > 4 {
            return Err(self.refuse("write a device as id, name, address, channels; a name cannot contain a comma"));
        }
        let address = self.part(2);
        if let Some(address) = address
            && !is_address(address)
        {
            return Err(self.refuse(format!("'{address}' is not an address such as 192.0.2.20 or 192.0.2.20:8081")));
        }
        let channels = match self.part(3) {
            None => None,
            Some(count) => match count.parse() {
                Ok(count @ 1..=MOST_CHANNELS) => Some(count),
                _ => return Err(self.refuse(format!("the number of channels must be 1 to {MOST_CHANNELS}, not '{count}'"))),
            },
        };
        let device = KnownDevice { id, key: None, address: address.map(str::to_owned), channels };
        Ok((device, self.part(1).map(str::to_owned)))
    }

    fn key(&self) -> Result<(String, String), String> {
        if self.parts == [MASK] {
            return Err(
                self.refuse("*** only stands for the keys saved before, which are gone now; enter the keys of all devices")
            );
        }
        let id = self.id()?;
        match self.part(1) {
            Some(key) if self.parts.len() == 2 => Ok((id, key.to_owned())),
            _ => Err(self.refuse("write a key as id, key")),
        }
    }
}

fn is_address(address: &str) -> bool {
    let (host, port) = address.split_once(':').map_or((address, None), |(host, port)| (host, Some(port)));
    let host_is_valid = if host.chars().all(|c| c.is_ascii_digit() || c == '.') {
        host.parse::<Ipv4Addr>().is_ok()
    } else {
        host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    };
    host_is_valid && port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(devices: &str, keys: &str) -> Result<Config, String> {
        Config::read(&BTreeMap::from([(DEVICES.to_owned(), devices.to_owned()), (DEVICE_KEYS.to_owned(), keys.to_owned())]))
    }

    fn refusal(devices: &str, keys: &str) -> String {
        read(devices, keys).map(drop).expect_err("the configuration is refused")
    }

    #[test]
    fn needs_no_field_at_all() {
        let config = Config::read(&BTreeMap::new()).unwrap();

        assert!(config.devices.is_empty());
    }

    #[test]
    fn joins_a_device_with_its_key() {
        let config =
            read("\n1000abcdef, Kitchen light, 192.0.2.20, 2\r\n1000abcd00\n", "1000abcdef, 3f0c-secret\n1000ffffff,other")
                .unwrap();

        let [plain, full, only_a_key] = &config.devices[..] else { panic!("three devices, not {:?}", config.devices) };
        assert_eq!((plain.id.as_str(), &plain.key, &plain.address, plain.channels), ("1000abcd00", &None, &None, None));
        assert_eq!(full.key.as_deref(), Some("3f0c-secret"));
        assert_eq!((full.address.as_deref(), full.channels), (Some("192.0.2.20"), Some(2)));
        assert_eq!((only_a_key.id.as_str(), only_a_key.key.as_deref()), ("1000ffffff", Some("other")));
        assert_eq!(config.names, BTreeMap::from([("1000abcdef".to_owned(), "Kitchen light".to_owned())]));
    }

    #[test]
    fn leaves_out_the_name_and_keeps_the_address() {
        let config = read("1000abcdef,,plug.example:8082", "").unwrap();

        assert_eq!(config.devices[0].address.as_deref(), Some("plug.example:8082"));
        assert!(config.names.is_empty());
    }

    #[test]
    fn names_the_field_and_the_line_it_refuses() {
        assert!(refusal("1000abcdef\n\nKitchen light", "").starts_with("devices, line 3: it must start with the device id"));
        assert!(refusal("1000abcdef\n1000abcdef", "").contains("line 2: the device 1000abcdef is listed twice"));
        assert!(refusal("1000abcdef, a, b, 1, 2", "").contains("a name cannot contain a comma"));
        assert!(refusal("", "1000abcdef").starts_with("deviceKeys, line 1: write a key as id, key"));
        assert!(refusal("", "1000abcdef,a\n1000abcdef,b").contains("two keys"));
    }

    #[test]
    fn refuses_an_address_the_plugin_cannot_reach_a_device_at() {
        for address in ["http://192.0.2.20", "192.0.2", "192.0.2.020", "::1", "192.0.2.20:0", "192.0.2.20:x", "a b"] {
            assert!(refusal(&format!("1000abcdef, , {address}"), "").contains("is not an address"), "{address}");
        }
    }

    #[test]
    fn refuses_a_number_of_channels_no_device_has() {
        for count in ["0", "5", "two"] {
            assert!(refusal(&format!("1000abcdef, , , {count}"), "").contains("must be 1 to 4"), "{count}");
        }
    }

    #[test]
    fn explains_the_mask_saved_in_place_of_the_keys() {
        assert!(refusal("", "***\n1000abcdef, new").starts_with("deviceKeys, line 1: *** only stands for the keys saved before"));
    }

    #[test]
    fn never_shows_a_key_in_a_refusal() {
        assert!(!refusal("", "1000abcdef, one-secret, two").contains("secret"));
    }
}
