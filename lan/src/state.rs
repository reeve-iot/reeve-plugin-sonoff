use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::{Error, Fields};

const SUPPORTED: [&str; 10] = [
    "diy_plug",
    "plug",
    "enhanced_plug",
    "th_plug",
    "strip",
    "multifun_switch",
    "switch_radar",
    "light",
    "diylight",
    "diy_light",
];
const FOUR_RELAYS: &str = "strip";
const MOTOR_MODE: u64 = 2;
const MOST_FIELDS: usize = 100;
const MOST_OUTLETS: usize = 16;
pub(crate) const GET_STATE: &str = "getState";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub channels: BTreeMap<u8, bool>,
    pub brightness: Option<u8>,
    pub meter: Meter,
    pub channel_power: BTreeMap<u8, f64>,
    pub temperature: Option<f64>,
    pub humidity: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Meter {
    pub power: Option<f64>,
    pub voltage: Option<f64>,
    pub current: Option<f64>,
    pub energy: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub channels: BTreeMap<u8, bool>,
    pub brightness: Option<u8>,
}

pub(crate) struct Request {
    pub command: &'static str,
    pub data: Fields,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    device_type: String,
    channels: Option<u8>,
    fields: Fields,
}

impl State {
    pub fn new(channels: Option<u8>) -> State {
        State { channels, ..State::default() }
    }

    pub fn supports(device_type: &str) -> bool {
        SUPPORTED.contains(&device_type)
    }

    pub fn update(&mut self, device_type: Option<&str>, update: Fields) -> Result<(), Error> {
        if let Some(device_type) = device_type {
            if !State::supports(device_type) {
                return Err(Error::UnsupportedType(device_type.into()));
            }
            self.device_type = device_type.into();
        }
        for (name, value) in update {
            let has_room = self.fields.len() < MOST_FIELDS;
            match self.fields.get_mut(&name) {
                Some(Value::Array(known)) if name == "switches" => merge_outlets(known, value),
                Some(known) => *known = value,
                None if has_room => {
                    self.fields.insert(name, value);
                }
                None => {}
            }
        }
        if self.fields.get("workMode").and_then(Value::as_u64) == Some(MOTOR_MODE) {
            return Err(Error::UnsupportedType("multifun_switch in motor mode".into()));
        }
        Ok(())
    }

    pub fn reading(&self) -> Reading {
        Reading {
            channels: self.channels(),
            brightness: self.fields.get("brightness").and_then(Value::as_u64).map(|percent| percent.min(100) as u8),
            meter: self.meter(),
            channel_power: (0..4)
                .filter_map(|outlet| Some((outlet, measured(self.fields.get(&format!("actPow_{outlet:02}")))?)))
                .collect(),
            temperature: plain_number(self.fields.get("currentTemperature").or(self.fields.get("temperature"))),
            humidity: plain_number(self.fields.get("currentHumidity").or(self.fields.get("humidity"))),
        }
    }

    pub fn refresh(&self) -> Request {
        let reading = self.reading();
        let measures = reading.meter != Meter::default() || reading.temperature.is_some() || reading.humidity.is_some();
        match self.fields.get("sledOnline") {
            _ if self.has_two_relays() => request("statistics", json!({})),
            Some(light) if measures => request("sledOnline", json!({"sledOnline": light})),
            _ => request(GET_STATE, json!({})),
        }
    }

    pub fn request(&self, change: &Change) -> Result<Request, Error> {
        let known = self.channels();
        if known.is_empty() {
            return Err(Error::StateUnknown);
        }
        if let Some(outlet) = change.channels.keys().find(|outlet| !known.contains_key(outlet)) {
            return Err(Error::ChannelUnknown(*outlet));
        }
        match change.brightness {
            Some(_) if !self.fields.contains_key("brightness") => Err(Error::NotDimmable),
            Some(percent) if change.channels.get(&0) != Some(&false) => Ok(self.dim(percent)),
            _ if self.fields.contains_key("switches") => {
                let switches: Vec<_> =
                    change.channels.iter().map(|(outlet, on)| json!({"outlet": outlet, "switch": word(*on)})).collect();
                Ok(request("switches", json!({"switches": switches})))
            }
            _ => Ok(self.switch(change.channels.get(&0).copied().unwrap_or_default())),
        }
    }

    fn has_two_relays(&self) -> bool {
        self.fields.contains_key("workMode")
    }

    fn channels(&self) -> BTreeMap<u8, bool> {
        let Some(Value::Array(outlets)) = self.fields.get("switches") else {
            return self.fields.get("switch").and_then(on).map(|on| (0, on)).into_iter().collect();
        };
        let count = self.channels.unwrap_or(match self.device_type.as_str() {
            FOUR_RELAYS => 4,
            _ if self.has_two_relays() => 2,
            _ => 1,
        });
        outlets
            .iter()
            .filter_map(|outlet| Some((u8::try_from(outlet["outlet"].as_u64()?).ok()?, on(&outlet["switch"])?)))
            .filter(|(outlet, _)| *outlet < count)
            .collect()
    }

    fn meter(&self) -> Meter {
        let read = |name: &str| measured(self.fields.get(name));
        let sum = |name: &str| match (read(&format!("{name}_00")), read(&format!("{name}_01"))) {
            (None, None) => None,
            (first, second) => Some(first.unwrap_or_default() + second.unwrap_or_default()),
        };
        Meter {
            power: read("power").or_else(|| sum("actPow")),
            voltage: read("voltage").or_else(|| read("voltage_00")),
            current: read("current").or_else(|| sum("current")),
            energy: read("totalKwh").or_else(|| read("monthKwh")).or_else(|| read("dayKwh")),
        }
    }

    fn switch(&self, on: bool) -> Request {
        if self.fields.contains_key("mainSwitch") {
            return request("switch", json!({"switch": word(on), "mainSwitch": word(on), "deviceType": "normal"}));
        }
        request("switch", json!({"switch": word(on)}))
    }

    fn dim(&self, percent: u8) -> Request {
        if self.fields.contains_key("mode") {
            return request("dimmable", json!({"switch": "on", "brightness": percent, "mode": 0}));
        }
        request("switch", json!({"switch": "on", "brightness": percent}))
    }
}

pub(crate) fn request(command: &'static str, data: Value) -> Request {
    let Value::Object(data) = data else { unreachable!("a request carries an object") };
    Request { command, data }
}

fn merge_outlets(known: &mut Vec<Value>, update: Value) {
    let Value::Array(update) = update else { return };
    for outlet in update {
        let has_room = known.len() < MOST_OUTLETS;
        match known.iter_mut().find(|other| other["outlet"] == outlet["outlet"]) {
            Some(other) => *other = outlet,
            None if has_room => known.push(outlet),
            None => {}
        }
    }
}

fn word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

fn on(value: &Value) -> Option<bool> {
    match value.as_str()? {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn plain_number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::String(text) => text.trim().parse().ok().filter(|number: &f64| number.is_finite()),
        value => value.as_f64(),
    }
}

fn measured(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(value) if value.is_i64() => value.as_f64().map(|hundredths| hundredths / 100.0),
        value => plain_number(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(device_type: &str, fields: Value) -> State {
        let mut state = State::default();
        state.update(Some(device_type), object(fields)).unwrap();
        state
    }

    fn object(fields: Value) -> Fields {
        fields.as_object().unwrap().clone()
    }

    fn four_outlets() -> Value {
        json!({"switches": [
            {"switch": "on", "outlet": 0}, {"switch": "off", "outlet": 1}, {"switch": "off", "outlet": 2}, {"switch": "on", "outlet": 3}
        ]})
    }

    #[test]
    fn a_plug_that_reports_four_outlets_has_one_channel() {
        assert_eq!(state("diy_plug", four_outlets()).reading().channels, BTreeMap::from([(0, true)]));
        assert_eq!(state("strip", four_outlets()).reading().channels.len(), 4);
    }

    #[test]
    fn a_device_cannot_make_its_state_grow_without_end() {
        let mut flood = state("strip", four_outlets());
        for number in 0..1000 {
            let field = format!("field{number}");
            flood.update(None, object(json!({field: 1, "switches": [{"switch": "on", "outlet": number}]}))).unwrap();
        }
        assert_eq!(flood.fields.len(), MOST_FIELDS);
        assert_eq!(flood.fields["switches"].as_array().unwrap().len(), MOST_OUTLETS);
        assert_eq!(flood.reading().channels.len(), 4);
    }

    #[test]
    fn the_configured_channel_count_wins() {
        let mut two = State::new(Some(2));
        two.update(Some("strip"), object(four_outlets())).unwrap();
        assert_eq!(two.reading().channels, BTreeMap::from([(0, true), (1, false)]));
        assert_eq!(
            two.request(&Change { channels: BTreeMap::from([(2, true)]), brightness: None }).err(),
            Some(Error::ChannelUnknown(2))
        );
    }

    #[test]
    fn a_partial_report_keeps_the_other_outlets() {
        let mut strip = state("strip", four_outlets());
        strip.update(None, object(json!({"switches": [{"switch": "on", "outlet": 1}]}))).unwrap();
        assert_eq!(strip.reading().channels, BTreeMap::from([(0, true), (1, true), (2, false), (3, true)]));
    }

    #[test]
    fn text_is_in_units_and_whole_numbers_are_in_hundredths() {
        let older = state("enhanced_plug", json!({"switch": "on", "power": "12.34", "voltage": "234.20", "current": "1.23"}));
        assert_eq!(older.reading().meter, Meter { power: Some(12.34), voltage: Some(234.2), current: Some(1.23), energy: None });

        let newer = state(
            "plug",
            json!({"switches": [{"switch": "on", "outlet": 0}],
            "power": 27607, "voltage": 23250, "current": 156, "dayKwh": 96, "monthKwh": 1228}),
        );
        assert_eq!(
            newer.reading().meter,
            Meter { power: Some(276.07), voltage: Some(232.5), current: Some(1.56), energy: Some(12.28) }
        );
    }

    #[test]
    fn the_two_meters_of_a_dual_relay_add_up() {
        let dual = state(
            "multifun_switch",
            json!({"workMode": 1, "switches": [{"switch": "on", "outlet": 0}, {"switch": "on", "outlet": 1}],
            "actPow_00": 1000, "actPow_01": 550, "current_00": 5, "current_01": 3, "voltage_00": 23010, "voltage_01": 23020}),
        )
        .reading();
        assert_eq!(dual.meter, Meter { power: Some(15.5), voltage: Some(230.1), current: Some(0.08), energy: None });
        assert_eq!(dual.channel_power, BTreeMap::from([(0, 10.0), (1, 5.5)]));
    }

    #[test]
    fn a_missing_sensor_reads_as_nothing_and_zero_degrees_as_zero() {
        let without =
            state("th_plug", json!({"switch": "on", "currentTemperature": "unavailable", "currentHumidity": "unavailable"}))
                .reading();
        assert_eq!((without.temperature, without.humidity), (None, None));
        let freezing =
            state("th_plug", json!({"switch": "on", "currentTemperature": "0.0", "currentHumidity": "56.9"})).reading();
        assert_eq!((freezing.temperature, freezing.humidity), (Some(0.0), Some(56.9)));
    }

    #[test]
    fn refuses_types_and_modes_it_cannot_drive_safely() {
        let mut state = State::default();
        assert_eq!(state.update(Some("rf"), Fields::new()), Err(Error::UnsupportedType("rf".into())));
        assert!(matches!(state.update(Some("multifun_switch"), object(json!({"workMode": 2}))), Err(Error::UnsupportedType(_))));
    }

    #[test]
    fn a_change_needs_a_known_state_and_a_dimmer() {
        let change = Change { channels: BTreeMap::new(), brightness: Some(40) };
        assert_eq!(State::default().request(&change).err(), Some(Error::StateUnknown));
        assert_eq!(state("plug", json!({"switch": "on"})).request(&change).err(), Some(Error::NotDimmable));
    }
}
