use reeve_plugin::records::DeviceCommand;
use reeve_plugin::{Error, Result, codes};
use sonoff_lan::Change;

pub fn change(command: &DeviceCommand) -> Result<Change> {
    let mut change = Change::default();
    for value in &command.values {
        match (channel(&value.key), value.bool_value, value.number_value) {
            (Some(channel), Some(on), _) => {
                change.channels.insert(channel, on);
            }
            (None, _, Some(percent)) if value.key == "light.brightness" => change.brightness = Some(percent.round() as u8),
            _ => {
                let reason = format!("'{}' cannot be set on a Sonoff device", value.key);
                return Err(Error::coded(codes::NOT_SUPPORTED, reason));
            }
        }
    }
    Ok(change)
}

fn channel(key: &str) -> Option<u8> {
    if key == "light.isOn" {
        return Some(0);
    }
    let channels = key.strip_prefix("switch.channels[").or_else(|| key.strip_prefix("outlet.channels["))?;
    channels.strip_suffix("].isOn")?.parse().ok()
}
