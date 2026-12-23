use std::collections::BTreeSet;

use reeve_plugin::records::*;
use sonoff_lan::Reading;

const WATT_HOURS_PER_KILOWATT_HOUR: f64 = 1000.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Abilities {
    channels: BTreeSet<u8>,
    channel_power: BTreeSet<u8>,
    brightness: bool,
    power: bool,
    voltage: bool,
    current: bool,
    energy: bool,
    temperature: bool,
    humidity: bool,
}

impl Abilities {
    pub fn learn(&mut self, reading: &Reading) {
        self.channels.extend(reading.channels.keys());
        self.channel_power.extend(reading.channel_power.keys());
        self.brightness |= reading.brightness.is_some();
        self.power |= reading.meter.power.is_some();
        self.voltage |= reading.meter.voltage.is_some();
        self.current |= reading.meter.current.is_some();
        self.energy |= reading.meter.energy.is_some();
        self.temperature |= reading.temperature.is_some();
        self.humidity |= reading.humidity.is_some();
    }

    fn kind(&self) -> Kind {
        if self.brightness {
            Kind::Light
        } else if self.power || self.voltage || self.current || self.energy {
            Kind::Outlet
        } else {
            Kind::Switch
        }
    }

    pub fn senses(&self) -> bool {
        self.temperature || self.humidity
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Light,
    Outlet,
    Switch,
}

pub fn sensor_of(id: &str) -> String {
    format!("{id}:sensor")
}

pub fn describe(id: &str, name: &str, can: &Abilities) -> Vec<TypedDiscoveredDevice> {
    let channels = || describe_channels(&can.channels);
    let mut devices: Vec<TypedDiscoveredDevice> = vec![match can.kind() {
        Kind::Light => {
            let brightness = DiscoveredNumericFeature::new("brightness", "Brightness", true)
                .with_min_value(1.0)
                .with_max_value(100.0)
                .with_step(1.0)
                .with_unit("%");
            let state = DiscoveredToggleFeature::new("state", "State", true);
            DiscoveredLightDevice::new(state, id, name).with_brightness(brightness).into()
        }
        Kind::Outlet => {
            let mut outlet = DiscoveredOutletDevice::new(channels(), id, name);
            outlet.power_watts = can.power.then(|| measurement("power", "Power", "W"));
            outlet.voltage_volts = can.voltage.then(|| measurement("voltage", "Voltage", "V"));
            outlet.current_amperes = can.current.then(|| measurement("current", "Current", "A"));
            outlet.energy_k_wh = can.energy.then(|| measurement("energy", "Energy", "kWh"));
            outlet
                .with_unmapped_properties(can.channel_power.iter().map(|channel| {
                    let (key, name) = channel_power(*channel);
                    DiscoveredUnmappedProperty::new(key, name, false, "number").with_unit("W")
                }))
                .into()
        }
        Kind::Switch => DiscoveredSwitchDevice::new(channels(), id, name).into(),
    }];
    if can.senses() {
        let mut sensor = DiscoveredSensorDevice::new(sensor_of(id), sensor_name(name));
        sensor.temperature = can.temperature.then(|| measurement("temperature", "Temperature", "°C"));
        sensor.humidity = can.humidity.then(|| measurement("humidity", "Humidity", "%"));
        devices.push(sensor.into());
    }
    devices
}

pub fn states(id: &str, name: &str, can: &Abilities, reading: &Reading) -> Vec<DeviceStateRequest> {
    let channels = || reading.channels.iter().map(|(channel, on)| (i32::from(*channel), *on));
    let state: CanonicalDevice = match can.kind() {
        Kind::Light => {
            let mut light = LightDevice::new(channels().any(|(_, on)| on), id, name, true);
            light.brightness = reading.brightness.map(i32::from);
            light.into()
        }
        Kind::Outlet => {
            let mut power = PowerSpec::new();
            power.power = reading.meter.power;
            power.voltage = reading.meter.voltage;
            power.current = reading.meter.current;
            power.energy = reading.meter.energy.map(|energy| energy * WATT_HOURS_PER_KILOWATT_HOUR);
            OutletDevice::new(channels().map(|(channel, on)| OutletChannel::new(channel, on)), id, name, true)
                .with_power(power)
                .with_unmapped_properties(can.channel_power.iter().map(|channel| {
                    let (key, name) = channel_power(*channel);
                    let mut property = CanonicalUnmappedProperty::new(key, UnmappedPropertyValueType::Number)
                        .with_display_name(name)
                        .with_unit("W");
                    property.current_value = reading.channel_power.get(channel).map(f64::to_string);
                    property
                }))
                .into()
        }
        Kind::Switch => SwitchDevice::new(channels().map(|(channel, on)| SwitchChannel::new(channel, on)), id, name, true).into(),
    };
    let mut states = vec![DeviceStateRequest::new(id).with_state(state)];
    if can.senses() {
        let mut sensor = SensorDevice::new(sensor_of(id), sensor_name(name), true);
        sensor.temperature = reading.temperature;
        sensor.humidity = reading.humidity;
        states.push(DeviceStateRequest::new(sensor_of(id)).with_state(sensor));
    }
    states
}

fn describe_channels(channels: &BTreeSet<u8>) -> Vec<DiscoveredSwitchChannel> {
    let name = |channel: u8| if channels.len() == 1 { "Switch".to_owned() } else { format!("Channel {}", channel + 1) };
    channels
        .iter()
        .map(|channel| DiscoveredSwitchChannel::new((*channel).into(), name(*channel), format!("switch_{channel}"), true))
        .collect()
}

fn measurement(key: &str, name: &str, unit: &str) -> DiscoveredNumericFeature {
    DiscoveredNumericFeature::new(key, name, false).with_unit(unit)
}

fn channel_power(channel: u8) -> (String, String) {
    (format!("sonoff.channel{}Power", channel + 1), format!("Power of channel {}", channel + 1))
}

fn sensor_name(name: &str) -> String {
    format!("{name} sensor")
}
