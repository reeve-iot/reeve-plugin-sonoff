use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use reeve_plugin::Result;
use reeve_plugin::harness::{Harness, Instance};
use serde_json::{Value, json};
use sonoff_simulator::{Answers, Kind, Options, Simulator};

use crate::sonoff;

const KEY: &str = "f0e1d2c3-aaaa-bbbb-cccc-0123456789ab";
const PATIENCE: Duration = Duration::from_secs(10);

fn plugin() -> Harness {
    Harness::new(sonoff())
}

fn simulate(kind: Kind) -> (String, Simulator) {
    simulate_with(kind, |_| {})
}

fn simulate_with(kind: Kind, adjust: impl FnOnce(&mut Options)) -> (String, Simulator) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let id = format!("20{:08x}", std::process::id() * 100 + NEXT.fetch_add(1, Ordering::Relaxed));
    let mut options = Options { kind, id: id.clone(), key: Some(KEY.into()), port: 0, multicast: false, answers: Answers::State };
    adjust(&mut options);
    (id, Simulator::start(options).unwrap())
}

fn configured(id: &str, simulator: &Simulator) -> Value {
    json!({"devices": format!("{id}, Desk, {}", simulator.address()), "deviceKeys": format!("{id}, {KEY}")})
}

fn wait(harness: &Harness, operation: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    let mut count = 1;
    loop {
        let asked = harness.wait_asked::<Value>(operation, count);
        count = asked.len() + 1;
        if let Some(found) = asked.into_iter().find(&wanted) {
            return found;
        }
    }
}

fn description(harness: &Harness, source: &str) -> Value {
    wait(harness, "device.discovered", |request| request["device"]["sourceId"] == source)["device"].clone()
}

fn state(harness: &Harness, source: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    wait(harness, "device.state", |request| request["sourceId"] == source && wanted(&request["state"]))["state"].clone()
}

fn command(instance: &Instance, source: &str, kind: &str, values: Value) -> Result<()> {
    instance.call("input.command", &json!({"sourceId": source, "command": {"deviceType": kind, "values": values}}))
}

fn health(instance: &Instance) -> (String, String) {
    let report: Value = instance.call("health.get", &()).unwrap();
    let text = |name: &str| report[name].as_str().unwrap_or_default().to_owned();
    (text("status"), text("message"))
}

fn wait_health(instance: &Instance, wanted: impl Fn(&str, &str) -> bool) -> String {
    let start = Instant::now();
    loop {
        let (status, message) = health(instance);
        if wanted(&status, &message) {
            return message;
        }
        assert!(start.elapsed() < PATIENCE, "{status}: {message}");
        std::thread::yield_now();
    }
}

#[test]
fn a_switch_is_described_reported_and_switched() {
    let (id, simulator) = simulate(Kind::Switch);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();

    let device = description(&harness, &id);
    assert_eq!((&device["deviceKind"], &device["friendlyName"]), (&json!("switch"), &json!("Desk")));
    assert_eq!(device["channels"].as_array().unwrap().len(), 1);
    assert_eq!(state(&harness, &id, |_| true)["channels"], json!([{"index": 0, "isOn": false}]));

    let on = json!([{"key": "switch.channels[0].isOn", "kind": "Toggle", "boolValue": true}]);
    command(&instance, &id, "Switch", on).unwrap();

    assert_eq!(simulator.state()["switch"], "on");
    state(&harness, &id, |state| state["channels"][0]["isOn"] == true);
    assert_eq!(health(&instance).0, "Healthy");
    instance.stop().unwrap();
}

#[test]
fn a_strip_switches_only_the_named_channel() {
    let (id, simulator) = simulate(Kind::Strip);
    let harness = plugin();
    let instance = harness
        .create(json!({"devices": format!("{id}, Desk, {}, 4", simulator.address()), "deviceKeys": format!("{id}, {KEY}")}));
    instance.start().unwrap();
    assert_eq!(state(&harness, &id, |_| true)["channels"].as_array().unwrap().len(), 4);

    let on = json!([{"key": "switch.channels[2].isOn", "kind": "Toggle", "boolValue": true}]);
    command(&instance, &id, "Switch", on).unwrap();

    let state = state(&harness, &id, |state| state["channels"][2]["isOn"] == true);
    assert_eq!(state["channels"][1]["isOn"], false);
    instance.stop().unwrap();
}

#[test]
fn a_dimmer_is_a_light() {
    let (id, simulator) = simulate(Kind::Dimmer);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    assert_eq!(description(&harness, &id)["deviceKind"], "light");

    let half = json!([
        {"key": "light.isOn", "kind": "Toggle", "boolValue": true},
        {"key": "light.brightness", "kind": "Number", "numberValue": 50.0}
    ]);
    command(&instance, &id, "Light", half).unwrap();

    state(&harness, &id, |state| state["isOn"] == true && state["brightness"] == 50);
    assert_eq!(simulator.state()["brightness"], 50);
    instance.stop().unwrap();
}

#[test]
fn a_plug_that_measures_is_an_outlet_in_canonical_units() {
    let (id, simulator) = simulate(Kind::PowerPlugNew);
    simulator.set("monthKwh", json!(1228));
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();

    let device = description(&harness, &id);
    assert_eq!((&device["deviceKind"], &device["energyKWh"]["unit"]), (&json!("outlet"), &json!("kWh")));
    let state = state(&harness, &id, |state| state["type"] == "Outlet");
    assert_eq!(state["power"]["energy"], 12280.0);
    instance.stop().unwrap();
}

#[test]
fn a_climate_switch_has_a_sensor_of_its_own() {
    let (id, simulator) = simulate(Kind::Climate);
    simulator.set("currentTemperature", json!("21.5"));
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();

    let sensor = format!("{id}:sensor");
    assert_eq!(description(&harness, &sensor)["friendlyName"], "Desk sensor");
    assert_eq!(state(&harness, &sensor, |_| true)["temperature"], 21.5);
    assert_eq!(state(&harness, &id, |_| true)["type"], "Switch");
    instance.stop().unwrap();
}

#[test]
fn a_device_in_diy_mode_needs_no_configuration() {
    let (id, _simulator) = simulate_with(Kind::DiySwitch, |options| {
        options.key = None;
        options.multicast = true;
    });
    let harness = plugin();
    let instance = harness.create(json!({}));
    instance.start().unwrap();

    assert_eq!(description(&harness, &id)["friendlyName"], format!("Sonoff {id}"));
    instance.stop().unwrap();
}

#[test]
fn an_encrypted_device_without_a_key_is_named_in_the_health() {
    let (id, _simulator) = simulate_with(Kind::Switch, |options| options.multicast = true);
    let harness = plugin();
    let instance = harness.create(json!({}));
    instance.start().unwrap();

    wait_health(&instance, |_, message| message.contains("without a device key") && message.contains(&id));
    instance.stop().unwrap();
}

#[test]
fn a_device_that_goes_away_is_offline_and_comes_back() {
    let (id, simulator) = simulate(Kind::Switch);
    let configuration = configured(&id, &simulator);
    let port = simulator.address().rsplit_once(':').unwrap().1.parse().unwrap();
    let harness = plugin();
    let instance = harness.create(configuration);
    instance.start().unwrap();
    state(&harness, &id, |_| true);

    drop(simulator);
    wait(&harness, "device.availability", |request| request["sourceId"] == *id && request["online"] == false);
    wait_health(&instance, |status, message| {
        status == "Degraded" && message.contains(&format!("Desk ({id})")) && message.contains("the device cannot be reached")
    });

    let again =
        Options { kind: Kind::Switch, id: id.clone(), key: Some(KEY.into()), port, multicast: false, answers: Answers::State };
    let _simulator = Simulator::start(again).unwrap();
    wait_health(&instance, |_, message| !message.contains("Desk"));
    assert_eq!(harness.asked::<Value>("device.availability").last().unwrap()["online"], true);
    instance.stop().unwrap();
}

#[test]
fn a_device_that_is_gone_when_the_plugin_starts_is_offline() {
    let harness = plugin();
    let instance = harness.create(json!({"deviceKeys": format!("1000000001, {KEY}")}));
    instance.start().unwrap();

    wait(&harness, "device.availability", |request| request["sourceId"] == "1000000001" && request["online"] == false);
    wait_health(&instance, |status, message| {
        status == "Degraded" && message.contains("1000000001: the device has not announced")
    });
    instance.stop().unwrap();
}

#[test]
fn a_device_with_an_address_is_not_advised_to_get_one() {
    let (id, simulator) = simulate(Kind::Switch);
    simulator.hold_answers();
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();

    let (_, message) = health(&instance);
    assert!(message.contains(&format!("Desk ({id}): no state yet.")), "{message}");
    simulator.release_answers();
    instance.stop().unwrap();
}

#[test]
fn a_resync_leaves_an_offline_device_offline() {
    let (id, simulator) = simulate(Kind::Switch);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    state(&harness, &id, |_| true);
    drop(simulator);
    wait(&harness, "device.availability", |request| request["sourceId"] == *id && request["online"] == false);
    let ours = || {
        let asked = harness.asked::<Value>("device.availability");
        asked.into_iter().filter(|request| request["sourceId"] == *id).collect::<Vec<_>>()
    };
    let before = ours().len();

    instance.call::<_, ()>("input.resync", &()).unwrap();

    let after = ours();
    assert!(after.len() > before);
    assert_eq!(after.last().unwrap()["online"], false);
    instance.stop().unwrap();
}

#[test]
fn a_command_whose_caller_gave_up_is_not_carried_out_later() {
    let (id, simulator) = simulate(Kind::Switch);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    state(&harness, &id, |_| true);
    let switch = |on: bool| {
        let values = json!([{"key": "switch.channels[0].isOn", "kind": "Toggle", "boolValue": on}]);
        json!({"sourceId": id, "command": {"deviceType": "Switch", "values": values}})
    };

    simulator.hold_answers();
    let first = instance.begin::<_, ()>("input.command", &switch(true));
    simulator.wait_for("switch", PATIENCE).unwrap();
    let second = instance.begin::<_, ()>("input.command", &switch(false));
    second.cancel();
    simulator.release_answers();

    first.wait().unwrap();
    assert!(second.wait().is_err());
    instance.stop().unwrap();
    assert_eq!(simulator.received().iter().filter(|request| request.command == "switch").count(), 1);
    assert_eq!(simulator.state()["switch"], "on");
}

#[test]
fn a_resync_describes_and_reports_everything_again() {
    let (id, simulator) = simulate(Kind::Switch);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    state(&harness, &id, |_| true);

    instance.call::<_, ()>("input.resync", &()).unwrap();

    let ours = |request: &Value| request["device"]["sourceId"] == *id;
    assert_eq!(harness.asked::<Value>("device.discovered").iter().filter(|request| ours(request)).count(), 2);
    instance.stop().unwrap();
}

#[test]
fn a_wrong_key_and_a_wrong_configuration_say_so_in_the_health() {
    let (id, simulator) = simulate_with(Kind::Switch, |options| options.key = Some("another".into()));
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    let message = wait_health(&instance, |status, message| status == "Degraded" && message.contains("check the device key"));
    assert!(!message.contains(KEY), "{message}");
    instance.stop().unwrap();

    let instance = harness.create(json!({"devices": "Desk lamp"}));
    instance.start().unwrap();
    assert_eq!(health(&instance).0, "NotConfigured");
    instance.stop().unwrap();
}

#[test]
fn a_command_that_cannot_be_carried_out_fails_with_the_reason() {
    let (id, simulator) = simulate(Kind::Switch);
    let harness = plugin();
    let instance = harness.create(configured(&id, &simulator));
    instance.start().unwrap();
    state(&harness, &id, |_| true);

    let mode = json!([{"key": "climate.mode", "kind": "Enum", "tokenValue": "heat"}]);
    assert_eq!(command(&instance, &id, "Climate", mode).unwrap_err().code(), Some("NOT_SUPPORTED"));
    let third = json!([{"key": "switch.channels[2].isOn", "kind": "Toggle", "boolValue": true}]);
    assert_eq!(command(&instance, &id, "Switch", third).unwrap_err().message(), "the device has no channel 3");
    let on = json!([{"key": "switch.channels[0].isOn", "kind": "Toggle", "boolValue": true}]);
    assert_eq!(command(&instance, "unknown", "Switch", on).unwrap_err().message(), "the device is not known");
    assert!(simulator.wait_for("switch", Duration::ZERO).is_none());
    instance.stop().unwrap();
}
