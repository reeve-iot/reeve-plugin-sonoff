use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::json;
use sonoff_lan::{Change, Error, Event, KnownDevice, Network, Reading, Settings};
use sonoff_simulator::{Answers, Kind, Options, Simulator};

const KEY: &str = "f0e1d2c3-aaaa-bbbb-cccc-0123456789ab";
const PATIENCE: Duration = Duration::from_secs(20);

fn device(kind: Kind) -> Options {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = std::process::id() * 100 + NEXT.fetch_add(1, Ordering::Relaxed);
    Options {
        kind,
        id: format!("10{number:08x}"),
        key: Some(KEY.into()),
        port: 0,
        multicast: true,
        answers: Answers::Acknowledgement,
    }
}

struct Listener {
    network: Network,
    events: Receiver<Event>,
}

impl Listener {
    fn start(multicast: bool, devices: Vec<KnownDevice>) -> Listener {
        let (sender, events) = channel();
        let settings = Settings { devices, poll_interval: Duration::from_millis(100), multicast };
        Listener { network: Network::start(settings, move |event| drop(sender.send(event))).unwrap(), events }
    }

    fn wait<T>(&self, what: &str, mut wanted: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = self.events.recv_timeout(PATIENCE).unwrap_or_else(|_| panic!("no event: {what}"));
            if let Some(found) = wanted(event) {
                return found;
            }
        }
    }

    fn reading(&self, wanted: &str, fits: impl Fn(&Reading) -> bool) -> Reading {
        self.wait("a report", |event| match event {
            Event::Reported { id, reading } if id == wanted && fits(&reading) => Some(reading),
            _ => None,
        })
    }

    fn problem(&self, wanted: &str) -> Error {
        self.wait("a problem", |event| match event {
            Event::Problem { id, reason } if id == wanted => Some(reason),
            _ => None,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.network.stop();
    }
}

fn known(options: &Options) -> KnownDevice {
    KnownDevice { id: options.id.clone(), key: options.key.clone(), ..KnownDevice::default() }
}

fn turn(outlet: u8, on: bool) -> Change {
    Change { channels: BTreeMap::from([(outlet, on)]), brightness: None }
}

#[test]
fn an_encrypted_switch_is_heard_and_switched() {
    let options = device(Kind::Switch);
    let listener = Listener::start(true, vec![known(&options)]);
    let simulator = Simulator::start(options.clone()).unwrap();

    assert_eq!(listener.reading(&options.id, |_| true).channels, BTreeMap::from([(0, false)]));
    listener.network.change(&options.id, &turn(0, true), || false).unwrap();

    assert_eq!(simulator.state()["switch"], "on");
    listener.reading(&options.id, |reading| reading.channels[&0]);
    simulator.set("switch", json!("off"));
    listener.reading(&options.id, |reading| !reading.channels[&0]);
}

#[test]
fn a_device_in_diy_mode_needs_no_configuration() {
    let options = Options { key: None, ..device(Kind::DiySwitch) };
    let listener = Listener::start(true, Vec::new());
    let simulator = Simulator::start(options.clone()).unwrap();

    assert_eq!(listener.reading(&options.id, |_| true).channels.len(), 1);
    listener.network.change(&options.id, &turn(0, true), || false).unwrap();

    assert_eq!(simulator.state()["switches"][0]["switch"], "on");
    assert_eq!(simulator.state()["switches"][1]["switch"], "off");
}

#[test]
fn an_encrypted_device_without_a_key_is_named_once_and_left_alone() {
    let options = device(Kind::Switch);
    let listener = Listener::start(true, Vec::new());
    let _simulator = Simulator::start(options.clone()).unwrap();

    let reason = listener.wait("an ignored device", |event| match event {
        Event::Ignored { id, reason } if id == options.id => Some(reason),
        _ => None,
    });

    assert_eq!(reason, Error::KeyMissing);
    assert_eq!(listener.network.change(&options.id, &turn(0, true), || false), Err(Error::UnknownDevice));
}

#[test]
fn a_wrong_key_is_a_problem_of_that_device() {
    let options = device(Kind::Switch);
    let listener = Listener::start(true, vec![KnownDevice { key: Some("wrong".into()), ..known(&options) }]);
    let _simulator = Simulator::start(options.clone()).unwrap();

    assert_eq!(listener.problem(&options.id), Error::KeyWrong);
}

#[test]
fn several_channels_change_in_one_request() {
    let options = device(Kind::Strip);
    let listener = Listener::start(true, vec![known(&options)]);
    let simulator = Simulator::start(options.clone()).unwrap();
    assert_eq!(listener.reading(&options.id, |_| true).channels.len(), 4);

    listener
        .network
        .change(&options.id, &Change { channels: BTreeMap::from([(1, true), (3, true)]), brightness: None }, || false)
        .unwrap();

    let switched = listener.reading(&options.id, |reading| reading.channels[&3]).channels;
    assert_eq!(switched, BTreeMap::from([(0, false), (1, true), (2, false), (3, true)]));
    assert_eq!(simulator.received().iter().filter(|request| request.command == "switches").count(), 1);
}

#[test]
fn both_generations_of_dimmers_take_a_brightness() {
    for (kind, command) in [(Kind::Dimmer, "dimmable"), (Kind::DimmerNew, "switch")] {
        let options = device(kind);
        let listener = Listener::start(true, vec![known(&options)]);
        let simulator = Simulator::start(options.clone()).unwrap();
        assert_eq!(listener.reading(&options.id, |_| true).brightness, Some(50));

        listener.network.change(&options.id, &Change { channels: BTreeMap::new(), brightness: Some(80) }, || false).unwrap();

        assert_eq!((&simulator.state()["switch"], &simulator.state()["brightness"]), (&json!("on"), &json!(80)));
        assert!(simulator.received().iter().any(|request| request.command == command));
        listener.network.change(&options.id, &turn(0, false), || false).unwrap();
        assert_eq!(simulator.state()["switch"], "off");
    }
}

#[test]
fn a_climate_switch_leaves_its_automatic_mode_when_it_is_switched() {
    let options = device(Kind::Climate);
    let listener = Listener::start(true, vec![known(&options)]);
    let simulator = Simulator::start(options.clone()).unwrap();
    let first = listener.reading(&options.id, |_| true);
    assert_eq!((first.temperature, first.humidity), (Some(21.8), Some(56.9)));

    listener.network.change(&options.id, &turn(0, true), || false).unwrap();

    assert_eq!(simulator.state()["switch"], "on");
}

#[test]
fn a_measuring_device_is_asked_to_announce_fresh_values() {
    for (kind, command) in [(Kind::PowerPlug, "sledOnline"), (Kind::DualRelay, "statistics")] {
        let options = device(kind);
        let listener = Listener::start(true, vec![known(&options)]);
        let simulator = Simulator::start(options.clone()).unwrap();
        listener.reading(&options.id, |_| true);

        assert!(simulator.wait_for(command, PATIENCE).is_some(), "{command} never came");
    }
}

#[test]
fn without_multicast_a_device_is_polled_where_its_firmware_answers() {
    let diy = Options { key: None, multicast: false, ..device(Kind::DiySwitch) };
    let encrypted = Options { multicast: false, answers: Answers::State, ..device(Kind::PowerPlugNew) };
    for options in [diy, encrypted] {
        let simulator = Simulator::start(options.clone()).unwrap();
        let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
        listener.reading(&options.id, |reading| !reading.channels[&0]);

        simulator.set("switches", json!([{"switch": "on", "outlet": 0}]));

        listener.reading(&options.id, |reading| reading.channels[&0]);
    }
}

#[test]
fn a_measuring_device_that_tells_its_state_only_to_get_state_shows_new_values() {
    for (kind, name) in [(Kind::PowerPlugNew, "power"), (Kind::DualRelay, "actPow_00")] {
        let options = Options { multicast: false, answers: Answers::StateToGetState, ..device(kind) };
        let simulator = Simulator::start(options.clone()).unwrap();
        let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
        listener.reading(&options.id, |_| true);

        simulator.set(name, json!(4200));

        listener.reading(&options.id, |reading| reading.meter.power == Some(42.0));
    }
}

#[test]
fn a_state_after_a_power_cut_counts_although_its_sequence_was_seen_before() {
    let options = device(Kind::Switch);
    let simulator = Simulator::start(options.clone()).unwrap();
    let listener = Listener::start(true, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
    listener.reading(&options.id, |reading| !reading.channels[&0]);

    simulator.cut_the_power("switch", json!("on"));

    listener.reading(&options.id, |reading| reading.channels[&0]);
}

#[test]
fn a_device_that_is_paired_again_is_a_problem_until_its_messages_can_be_read() {
    let options = Options { multicast: false, answers: Answers::State, ..device(Kind::Switch) };
    let simulator = Simulator::start(options.clone()).unwrap();
    let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
    listener.reading(&options.id, |_| true);

    simulator.pair_again("another key");
    assert_eq!(listener.problem(&options.id), Error::Refused(400));

    simulator.pair_again(KEY);
    listener.wait("solved", |event| matches!(event, Event::Solved { .. }).then_some(()));
}

#[test]
fn a_device_that_never_shows_up_is_offline() {
    let listener = Listener::start(false, vec![known(&device(Kind::Switch))]);

    let reason = listener.wait("offline", |event| if let Event::Offline { reason, .. } = event { Some(reason) } else { None });

    assert_eq!(reason, Error::AddressUnknown);
}

#[test]
fn repeated_reports_leave_an_offline_device_offline() {
    let options = Options { key: None, multicast: false, ..device(Kind::DiySwitch) };
    let simulator = Simulator::start(options.clone()).unwrap();
    let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
    listener.reading(&options.id, |_| true);
    drop(simulator);
    let offline = |event| matches!(event, Event::Offline { .. }).then_some(());
    listener.wait("offline", offline);

    listener.network.repeat_reports();

    listener.reading(&options.id, |_| true);
    listener.wait("offline again", offline);
}

#[test]
fn a_command_that_was_given_up_is_not_sent() {
    let options = Options { multicast: false, answers: Answers::State, ..device(Kind::Switch) };
    let simulator = Simulator::start(options.clone()).unwrap();
    let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);
    listener.reading(&options.id, |_| true);

    assert_eq!(listener.network.change(&options.id, &turn(0, true), || true), Err(Error::GivenUp));
    listener.network.change(&options.id, &turn(0, false), || false).unwrap();

    let switched: Vec<_> = simulator.received().into_iter().filter(|request| request.command == "switch").collect();
    assert_eq!(switched.len(), 1);
    assert_eq!(switched[0].data["switch"], "off");
}

#[test]
fn a_listener_that_died_is_a_failure_of_multicast() {
    let options = device(Kind::Switch);
    let wanted = options.id.clone();
    let settings = Settings { devices: Vec::new(), poll_interval: Duration::from_millis(100), multicast: true };
    let network = Network::start(settings, move |event| {
        assert!(!matches!(event, Event::Ignored { id, .. } if id == wanted), "a fault of the listener");
    })
    .unwrap();
    let _simulator = Simulator::start(options).unwrap();

    let start = std::time::Instant::now();
    while network.multicast_failure().is_none() {
        assert!(start.elapsed() < PATIENCE, "nobody noticed");
        std::thread::yield_now();
    }
    network.stop();
}

#[test]
fn without_multicast_firmware_that_only_acknowledges_is_reported() {
    for answers in [Answers::Acknowledgement, Answers::NothingToGetState] {
        let options = Options { multicast: false, answers, ..device(Kind::Switch) };
        let simulator = Simulator::start(options.clone()).unwrap();
        let listener = Listener::start(false, vec![KnownDevice { address: Some(simulator.address()), ..known(&options) }]);

        assert_eq!(listener.problem(&options.id), Error::StateOnlyOverMulticast);
        assert_eq!(listener.network.change(&options.id, &turn(0, true), || false), Err(Error::StateUnknown));
        assert_eq!(listener.network.devices_without_state(), vec![options.id.clone()]);
    }
}

#[test]
fn without_multicast_a_wrong_key_is_not_mistaken_for_missing_multicast() {
    let options = Options { multicast: false, answers: Answers::State, ..device(Kind::Switch) };
    let simulator = Simulator::start(options.clone()).unwrap();
    let known = KnownDevice { address: Some(simulator.address()), key: Some("wrong".into()), ..known(&options) };
    let listener = Listener::start(false, vec![known]);

    assert_eq!(listener.problem(&options.id), Error::Refused(400));
}

#[test]
fn a_device_that_disappears_goes_offline_and_comes_back() {
    let options = Options { key: None, multicast: false, ..device(Kind::DiySwitch) };
    let simulator = Simulator::start(options.clone()).unwrap();
    let address = simulator.address();
    let port = address.rsplit(':').next().unwrap().parse().unwrap();
    let listener = Listener::start(false, vec![KnownDevice { address: Some(address), ..known(&options) }]);
    let online = |event| matches!(event, Event::Online { .. }).then_some(());
    listener.wait("online", online);

    drop(simulator);
    listener.wait("offline", |event| matches!(event, Event::Offline { .. }).then_some(()));
    let _again = Simulator::start(Options { port, ..options }).unwrap();

    listener.wait("online again", online);
}

#[test]
fn another_device_at_the_address_is_a_problem() {
    let options = Options { key: None, multicast: false, ..device(Kind::DiySwitch) };
    let simulator = Simulator::start(options).unwrap();
    let wanted = KnownDevice { id: "1000000000".into(), address: Some(simulator.address()), ..KnownDevice::default() };
    let listener = Listener::start(false, vec![wanted]);

    assert_eq!(listener.problem("1000000000"), Error::Refused(404));
}
