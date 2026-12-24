use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use reeve_plugin::records::{DeviceAvailabilityRequest, DeviceDiscoveredRequest, HealthReport, PluginHealthStatus};
use reeve_plugin::{Host, Result};
use sonoff_lan::{Error, Event, KnownDevice, MOST_FOUND_DEVICES, Reading};

use crate::devices::{self, Abilities};
use crate::lock;

pub struct Reporter {
    host: Host,
    names: BTreeMap<String, String>,
    devices: Mutex<BTreeMap<String, Device>>,
    without_key: Mutex<Vec<String>>,
    crowded: AtomicBool,
}

#[derive(Default)]
struct Device {
    can: Abilities,
    described: Option<Abilities>,
    offline: Option<Error>,
    problem: Option<Error>,
}

impl Reporter {
    pub fn new(host: Host, names: BTreeMap<String, String>) -> Reporter {
        Reporter { host, names, devices: Mutex::default(), without_key: Mutex::default(), crowded: AtomicBool::new(false) }
    }

    pub fn take(&self, event: Event) {
        match event {
            Event::Reported { id, reading } => self.deliver(&id, |reporter| reporter.report(&id, &reading)),
            Event::Online { id } => {
                self.update(&id, |device| device.offline = None);
                self.deliver(&id, |reporter| reporter.available(&id, true));
            }
            Event::Offline { id, reason } => {
                self.host.warning(format!("{}: {reason}.", self.label(&id)));
                self.update(&id, |device| device.offline = Some(reason));
                self.deliver(&id, |reporter| reporter.available(&id, false));
            }
            Event::Problem { id, reason } => {
                self.host.warning(format!("{}: {reason}.", self.label(&id)));
                self.update(&id, |device| device.problem = Some(reason));
            }
            Event::Solved { id } => self.update(&id, |device| device.problem = None),
            Event::Ignored { id, reason } => {
                self.host.info(format!("The device {id} is left out: {reason}."));
                if reason == Error::KeyMissing {
                    lock(&self.without_key).push(id);
                }
            }
            Event::Crowded => {
                self.host.warning(crowd());
                self.crowded.store(true, Ordering::Relaxed);
            }
        }
    }

    pub fn forget_descriptions(&self) {
        lock(&self.devices).values_mut().for_each(|device| device.described = None);
    }

    pub fn health(&self, configured: &[KnownDevice], without_state: &[String], deaf: Option<String>) -> HealthReport {
        let devices = lock(&self.devices);
        let known: BTreeSet<&String> = devices.keys().chain(without_state).collect();
        let has_address = |id: &str| configured.iter().any(|device| device.id == id && device.address.is_some());
        let mut by_reason: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for id in &known {
            let reason = match devices.get(*id).and_then(|device| device.problem.as_ref().or(device.offline.as_ref())) {
                Some(reason) => reason.to_string(),
                None if !without_state.contains(id) => continue,
                None if has_address(id) => "no state yet".to_owned(),
                None => "no state yet; if it stays silent, set its address".to_owned(),
            };
            by_reason.entry(reason).or_default().push(self.label(id));
        }
        let mut troubles = Vec::new();
        troubles.extend((!by_reason.is_empty()).then(|| not_ready(known.len(), &by_reason)));
        troubles.extend(deaf.map(|reason| format!("Announcements of the devices cannot be received: {reason}.")));
        troubles.extend(self.crowded.load(Ordering::Relaxed).then(crowd));
        if !troubles.is_empty() {
            return HealthReport::new(PluginHealthStatus::Degraded).with_message(troubles.join(" "));
        }

        let mut message = match devices.len() {
            0 => "No devices yet.".to_owned(),
            1 => "1 device.".to_owned(),
            count => format!("{count} devices."),
        };
        let without_key = lock(&self.without_key);
        if !without_key.is_empty() {
            message += &format!(" Encrypted devices without a device key: {}.", without_key.join(", "));
        }
        HealthReport::new(PluginHealthStatus::Healthy).with_message(message)
    }

    fn report(&self, id: &str, reading: &Reading) -> Result<()> {
        let name = self.name(id);
        let (can, is_new) = self.update(id, |device| {
            device.can.learn(reading);
            (device.can.clone(), device.described.as_ref() != Some(&device.can))
        });
        if is_new {
            for device in devices::describe(id, &name, &can) {
                self.host.device_discovered(&DeviceDiscoveredRequest::new(device))?;
            }
            self.update(id, |device| device.described = Some(can.clone()));
        }
        for state in devices::states(id, &name, &can, reading) {
            self.host.device_state(&state)?;
        }
        Ok(())
    }

    fn available(&self, id: &str, online: bool) -> Result<()> {
        let may_have_a_sensor = self.update(id, |device| device.described.as_ref().is_none_or(Abilities::senses));
        for source in std::iter::once(id.to_owned()).chain(may_have_a_sensor.then(|| devices::sensor_of(id))) {
            self.host.device_availability(&DeviceAvailabilityRequest::new(source, online))?;
        }
        Ok(())
    }

    fn deliver(&self, id: &str, report: impl FnOnce(&Reporter) -> Result<()>) {
        if let Err(error) = report(self)
            && !self.host.is_cancelled()
        {
            self.host.warning(format!("{}: Reeve did not take a report: {error}", self.label(id)));
        }
    }

    fn update<T>(&self, id: &str, change: impl FnOnce(&mut Device) -> T) -> T {
        change(lock(&self.devices).entry(id.to_owned()).or_default())
    }

    fn name(&self, id: &str) -> String {
        self.names.get(id).cloned().unwrap_or_else(|| format!("Sonoff {id}"))
    }

    fn label(&self, id: &str) -> String {
        self.names.get(id).map_or_else(|| id.to_owned(), |name| format!("{name} ({id})"))
    }
}

fn not_ready(known: usize, by_reason: &BTreeMap<String, Vec<String>>) -> String {
    let count: usize = by_reason.values().map(Vec::len).sum();
    let mut message = format!("Devices not ready: {count} of {known}.");
    for (reason, labels) in by_reason {
        message += &format!(" {}: {reason}.", labels.join(", "));
    }
    message
}

fn crowd() -> String {
    format!(
        "More than {MOST_FOUND_DEVICES} devices that are not configured announce themselves, and the others are left out. \
        Enter your own devices in the configuration and restart the instance."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_devices_that_are_not_ready_and_joins_those_with_the_same_reason() {
        let by_reason = BTreeMap::from([
            ("the key is wrong".to_owned(), vec!["Desk".to_owned()]),
            ("no answer".to_owned(), vec!["Lamp".to_owned(), "Pump".to_owned()]),
        ]);

        assert_eq!(not_ready(9, &by_reason), "Devices not ready: 3 of 9. Lamp, Pump: no answer. Desk: the key is wrong.");
    }
}
