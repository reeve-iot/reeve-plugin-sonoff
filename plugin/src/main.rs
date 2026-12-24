mod commands;
mod config;
mod devices;
mod reporter;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use reeve_plugin::records::{HealthReport, InputCommandRequest, PluginHealthStatus};
use reeve_plugin::{CallHost, Error, Host, Plugin, PluginType, Result, plugin};
use sonoff_lan::{Network, Settings};

use config::Config;
use reporter::Reporter;

#[cfg(not(test))]
const POLL_INTERVAL: Duration = Duration::from_secs(10);
#[cfg(test)]
const POLL_INTERVAL: Duration = Duration::from_millis(50);

struct Sonoff {
    reporter: Arc<Reporter>,
    config: Result<Config, String>,
    network: Mutex<Option<Arc<Network>>>,
}

fn main() -> ExitCode {
    sonoff().run()
}

fn sonoff() -> PluginType<Sonoff> {
    plugin::<Sonoff>("sonoff")
        .health_get(|sonoff, _| Ok(sonoff.health()))
        .input_command(|sonoff, caller, request| sonoff.command(caller, &request))
        .input_resync(|sonoff, _| sonoff.resync())
}

impl Plugin for Sonoff {
    type Config = BTreeMap<String, String>;

    fn create(host: Host, fields: Self::Config) -> Result<Self> {
        let config = Config::read(&fields);
        let names = config.as_ref().map(|config| config.names.clone()).unwrap_or_default();
        Ok(Sonoff { reporter: Arc::new(Reporter::new(host, names)), config, network: Mutex::default() })
    }

    fn start(self: &Arc<Self>) -> Result<()> {
        let Ok(config) = &self.config else { return Ok(()) };
        let settings = Settings { devices: config.devices.clone(), poll_interval: POLL_INTERVAL, multicast: true };
        let reporter = self.reporter.clone();
        *lock(&self.network) = Some(Arc::new(Network::start(settings, move |event| reporter.take(event))?));
        Ok(())
    }

    fn stop(&self) -> Result<()> {
        let network = lock(&self.network).take();
        if let Some(network) = network {
            network.stop();
        }
        Ok(())
    }
}

impl Sonoff {
    fn command(&self, caller: &CallHost, request: &InputCommandRequest) -> Result<()> {
        let change = commands::change(&request.command)?;
        let network = self.network().ok_or_else(|| Error::new("the plugin is not running"))?;
        Ok(network.change(&request.source_id, &change, || caller.is_cancelled())?)
    }

    fn network(&self) -> Option<Arc<Network>> {
        lock(&self.network).clone()
    }

    fn resync(&self) -> Result<()> {
        if let Some(network) = self.network() {
            self.reporter.forget_descriptions();
            network.repeat_reports();
        }
        Ok(())
    }

    fn health(&self) -> HealthReport {
        let config = match &self.config {
            Ok(config) => config,
            Err(reason) => return HealthReport::new(PluginHealthStatus::NotConfigured).with_message(reason),
        };
        let Some(network) = self.network() else {
            return HealthReport::new(PluginHealthStatus::Unknown).with_message("Not started.");
        };
        let relies_on_multicast = config.devices.is_empty() || config.devices.iter().any(|device| device.address.is_none());
        let deaf = network.multicast_failure().filter(|_| relies_on_multicast);
        self.reporter.health(&config.devices, &network.devices_without_state(), deaf)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
