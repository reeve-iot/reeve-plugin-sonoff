use serde_json::{Map, Value, json};

use crate::crypt::{decrypt, encrypt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    DiySwitch,
    Strip,
    PowerPlug,
    PowerPlugNew,
    DualRelay,
    Dimmer,
    DimmerNew,
    Climate,
}

impl Kind {
    pub const ALL: [(&str, Kind); 9] = [
        ("switch", Kind::Switch),
        ("diy-switch", Kind::DiySwitch),
        ("strip", Kind::Strip),
        ("power-plug", Kind::PowerPlug),
        ("power-plug-new", Kind::PowerPlugNew),
        ("dual-relay", Kind::DualRelay),
        ("dimmer", Kind::Dimmer),
        ("dimmer-new", Kind::DimmerNew),
        ("climate", Kind::Climate),
    ];

    fn announced_type(self) -> &'static str {
        match self {
            Kind::Switch | Kind::PowerPlugNew | Kind::DimmerNew => "plug",
            Kind::DiySwitch => "diy_plug",
            Kind::Strip => "strip",
            Kind::PowerPlug => "enhanced_plug",
            Kind::DualRelay => "multifun_switch",
            Kind::Dimmer => "diylight",
            Kind::Climate => "th_plug",
        }
    }

    fn first_state(self) -> Value {
        let outlets = |count: u8| (0..count).map(|outlet| json!({"switch": "off", "outlet": outlet})).collect::<Vec<_>>();
        match self {
            Kind::Switch => {
                json!({"switch": "off", "startup": "off", "pulse": "off", "pulseWidth": 500, "sledOnline": "on", "rssi": -52})
            }
            Kind::DiySwitch => json!({"switches": outlets(4), "sledOnline": "on", "fwVersion": "1.4.0", "rssi": -60,
                "configure": [{"startup": "off", "outlet": 0}, {"startup": "off", "outlet": 1}, {"startup": "off", "outlet": 2}, {"startup": "off", "outlet": 3}]}),
            Kind::Strip => json!({"switches": outlets(4), "sledOnline": "on", "rssi": -60}),
            Kind::PowerPlug => {
                json!({"switch": "off", "sledOnline": "on", "power": "0.00", "voltage": "230.10", "current": "0.00", "rssi": -47})
            }
            Kind::PowerPlugNew => {
                json!({"switches": outlets(1), "sledOnline": "on", "power": 0, "voltage": 23010, "current": 0, "dayKwh": 7, "monthKwh": 125})
            }
            Kind::DualRelay => json!({"switches": outlets(2), "workMode": 1, "sledOnline": "on", "actPow_00": 0, "actPow_01": 0,
                "voltage_00": 23010, "voltage_01": 23010, "current_00": 0, "current_01": 0}),
            Kind::Dimmer => {
                json!({"switch": "off", "mode": 0, "brightness": 50, "brightMin": 0, "brightMax": 255, "startup": "on", "rssi": -67})
            }
            Kind::DimmerNew => {
                json!({"switch": "off", "brightness": 50, "sledOnline": "on", "power": 0, "voltage": 23010, "current": 0})
            }
            Kind::Climate => json!({"switch": "off", "mainSwitch": "off", "deviceType": "normal", "sensorType": "AM2301",
                "currentTemperature": "21.8", "currentHumidity": "56.9", "sledOnline": "on"}),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    Acknowledgement,
    State,
    StateToGetState,
    NothingToGetState,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub kind: Kind,
    pub id: String,
    pub key: Option<String>,
    pub port: u16,
    pub multicast: bool,
    pub answers: Answers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Received {
    pub command: String,
    pub data: Value,
}

pub struct Device {
    options: Options,
    state: Map<String, Value>,
    sequence: u64,
    received: Vec<Received>,
}

pub enum Outcome {
    Json(Value),
    NotFound,
}

impl Device {
    pub fn new(options: Options) -> Device {
        let Value::Object(state) = options.kind.first_state() else { unreachable!() };
        Device { options, state, sequence: 1, received: Vec::new() }
    }

    pub fn state(&self) -> Value {
        Value::Object(self.state.clone())
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn received(&self) -> Vec<Received> {
        self.received.clone()
    }

    pub fn set(&mut self, name: &str, value: Value) {
        self.state.insert(name.into(), value);
        self.sequence += 1;
    }

    pub fn restart(&mut self, name: &str, value: Value) {
        self.state.insert(name.into(), value);
        self.sequence = 1;
    }

    pub fn pair(&mut self, key: &str) {
        self.options.key = Some(key.into());
    }

    pub fn text_record(&self) -> Vec<(String, String)> {
        let mut text = vec![
            ("txtvers".to_string(), "1".to_string()),
            ("id".into(), self.options.id.clone()),
            ("type".into(), self.options.kind.announced_type().into()),
            ("apivers".into(), "1".into()),
            ("seq".into(), self.sequence.to_string()),
        ];
        let state = self.state().to_string();
        match &self.options.key {
            Some(key) => {
                let (data, iv) = encrypt(&state, key);
                text.extend([("encrypt".into(), "true".into()), ("iv".into(), iv), ("data".into(), data)]);
            }
            None => text.push(("data".into(), state)),
        }
        text
    }

    pub fn handle(&mut self, command: &str, body: &str) -> Outcome {
        if command == "getState" && self.options.answers == Answers::NothingToGetState {
            return Outcome::NotFound;
        }
        let mut answer = match self.obey(command, body) {
            Ok(()) => json!({"error": 0}),
            Err(code) => json!({"error": code}),
        };
        answer["seq"] = self.sequence.into();
        if answer["error"] == 0 {
            self.add_state(command, &mut answer);
        }
        Outcome::Json(answer)
    }

    fn add_state(&self, command: &str, answer: &mut Value) {
        match &self.options.key {
            None if command == "info" => answer["data"] = self.state(),
            Some(key) if self.tells_its_state(command) => {
                let (data, iv) = encrypt(&self.state().to_string(), key);
                answer["encrypt"] = true.into();
                answer["data"] = data.into();
                answer["iv"] = iv.into();
            }
            _ => {}
        }
    }

    fn tells_its_state(&self, command: &str) -> bool {
        match self.options.answers {
            Answers::State => true,
            Answers::StateToGetState => command == "getState",
            Answers::Acknowledgement | Answers::NothingToGetState => false,
        }
    }

    fn obey(&mut self, command: &str, body: &str) -> Result<(), u16> {
        let request: Value = serde_json::from_str(body).map_err(|_| 400u16)?;
        if request["deviceid"] != self.options.id.as_str() {
            return Err(404);
        }
        let data = match &self.options.key {
            None => request["data"].clone(),
            Some(_) if request["encrypt"] != true => return Err(401),
            Some(key) => {
                let (data, iv) = (request["data"].as_str().ok_or(400u16)?, request["iv"].as_str().ok_or(400u16)?);
                serde_json::from_str(&decrypt(data, iv, key).ok_or(400u16)?).map_err(|_| 400u16)?
            }
        };
        self.received.push(Received { command: command.into(), data: data.clone() });
        self.apply(command, &data)
    }

    fn apply(&mut self, command: &str, data: &Value) -> Result<(), u16> {
        match command {
            "info" | "getState" => return Ok(()),
            "statistics" if self.options.kind == Kind::DualRelay => {}
            "sledOnline" if ["on", "off"].map(Value::from).contains(&data["sledOnline"]) => {
                self.state.insert("sledOnline".into(), data["sledOnline"].clone());
            }
            "switches" => self.switch_outlets(data["switches"].as_array().ok_or(422u16)?)?,
            "switch" if self.state.contains_key("switch") => self.switch(data)?,
            "dimmable" if self.options.kind == Kind::Dimmer => {
                if data["switch"] != "on" || !(1..=100).contains(&data["brightness"].as_i64().unwrap_or(0)) {
                    return Err(400);
                }
                self.state.insert("switch".into(), "on".into());
                self.state.insert("brightness".into(), data["brightness"].clone());
            }
            _ => return Err(422),
        }
        self.sequence += 1;
        Ok(())
    }

    fn switch(&mut self, data: &Value) -> Result<(), u16> {
        if data["switch"] != "on" && data["switch"] != "off" {
            return Err(422);
        }
        if self.options.kind == Kind::Climate && (data["mainSwitch"] != data["switch"] || data["deviceType"] != "normal") {
            return Err(422);
        }
        self.state.insert("switch".into(), data["switch"].clone());
        if self.options.kind == Kind::DimmerNew && data["brightness"].is_u64() {
            self.state.insert("brightness".into(), data["brightness"].clone());
        }
        Ok(())
    }

    fn switch_outlets(&mut self, wanted: &[Value]) -> Result<(), u16> {
        let outlets = self.state.get_mut("switches").and_then(Value::as_array_mut).ok_or(422u16)?;
        for change in wanted {
            let outlet = outlets.iter_mut().find(|outlet| outlet["outlet"] == change["outlet"]).ok_or(422u16)?;
            outlet["switch"] = change["switch"].clone();
        }
        Ok(())
    }
}
