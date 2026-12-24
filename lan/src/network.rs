use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::announcement::{Announcement, DEFAULT_PORT};
use crate::cipher::Body;
use crate::client;
use crate::discovery::Discovery;
use crate::state::{Change, GET_STATE, Reading, Request, State, request};
use crate::turns::{Turn, Turns};
use crate::{Error, Fields};

pub const MOST_FOUND_DEVICES: usize = 64;
const LONGEST_PAUSE_BETWEEN_QUERIES: Duration = Duration::from_secs(60);
const FAILURES_UNTIL_OFFLINE: u8 = 3;
const STACK_OF_A_THREAD: usize = 512 * 1024;
const UNREADABLE_REQUEST: i64 = 400;

#[derive(Debug, Clone, Default)]
pub struct KnownDevice {
    pub id: String,
    pub key: Option<String>,
    pub address: Option<String>,
    pub channels: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub devices: Vec<KnownDevice>,
    pub poll_interval: Duration,
    pub multicast: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Reported { id: String, reading: Reading },
    Online { id: String },
    Offline { id: String, reason: Error },
    Problem { id: String, reason: Error },
    Solved { id: String },
    Ignored { id: String, reason: Error },
    Crowded,
}

pub struct Network {
    inner: Arc<Inner>,
}

impl Network {
    pub fn start(settings: Settings, sink: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Network> {
        let inner = Arc::new(Inner {
            devices: Mutex::default(),
            ignored: Mutex::default(),
            crowded: AtomicBool::new(false),
            threads: Mutex::default(),
            listener: Mutex::default(),
            multicast_failure: Mutex::default(),
            stopped: Mutex::new(false),
            stopping: Condvar::new(),
            poll_interval: settings.poll_interval,
            sink: Box::new(sink),
        });
        let network = Network { inner };
        if let Err(error) = network.begin(settings.devices, settings.multicast) {
            network.stop();
            return Err(error);
        }
        Ok(network)
    }

    fn begin(&self, devices: Vec<KnownDevice>, multicast: bool) -> io::Result<()> {
        for device in devices {
            self.inner.adopt(device, false)?;
        }
        if multicast {
            *lock(&self.inner.listener) = Some(self.inner.spawn(Inner::listen)?);
        }
        Ok(())
    }

    pub fn change(&self, id: &str, change: &Change, given_up: impl Fn() -> bool) -> Result<(), Error> {
        self.inner.change(id, change, given_up)
    }

    pub fn repeat_reports(&self) {
        for device in self.inner.all() {
            let live = lock(&device.live);
            if let Some(reading) = &live.reported {
                self.inner.emit(Event::Reported { id: device.known.id.clone(), reading: reading.clone() });
            }
            let id = device.known.id.clone();
            match &live.presence {
                Presence::Unknown => {}
                Presence::Online => self.inner.emit(Event::Online { id }),
                Presence::Offline(reason) => self.inner.emit(Event::Offline { id, reason: reason.clone() }),
            }
        }
    }

    pub fn devices_without_state(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .inner
            .all()
            .iter()
            .filter(|device| lock(&device.live).reported.is_none())
            .map(|device| device.known.id.clone())
            .collect();
        ids.sort();
        ids
    }

    pub fn multicast_failure(&self) -> Option<String> {
        let died = lock(&self.inner.listener).as_ref().is_some_and(JoinHandle::is_finished);
        let failure = lock(&self.inner.multicast_failure).clone();
        failure.or_else(|| died.then(|| "the listener stopped after a fault; restart the instance".to_owned()))
    }

    pub fn stop(&self) {
        *lock(&self.inner.stopped) = true;
        self.inner.stopping.notify_all();
        let listener = lock(&self.inner.listener).take();
        if let Some(listener) = listener {
            let _ = listener.join();
        }
        let threads = std::mem::take(&mut *lock(&self.inner.threads));
        for thread in threads {
            let _ = thread.join();
        }
    }
}

struct Device {
    known: KnownDevice,
    found: bool,
    turns: Turns,
    live: Mutex<Live>,
}

#[derive(Default)]
enum Presence {
    #[default]
    Unknown,
    Online,
    Offline(Error),
}

#[derive(Default)]
struct Live {
    address: Option<String>,
    last_heard: Option<(String, Body)>,
    state: State,
    reported: Option<Reading>,
    heard: bool,
    presence: Presence,
    failed_polls: u8,
    polls_without_state: u8,
    problem: Option<Error>,
}

struct Inner {
    devices: Mutex<HashMap<String, Arc<Device>>>,
    ignored: Mutex<HashSet<String>>,
    crowded: AtomicBool,
    threads: Mutex<Vec<JoinHandle<()>>>,
    listener: Mutex<Option<JoinHandle<()>>>,
    multicast_failure: Mutex<Option<String>>,
    stopped: Mutex<bool>,
    stopping: Condvar,
    poll_interval: Duration,
    sink: Box<dyn Fn(Event) + Send + Sync>,
}

impl Inner {
    fn emit(&self, event: Event) {
        (self.sink)(event);
    }

    fn all(&self) -> Vec<Arc<Device>> {
        lock(&self.devices).values().cloned().collect()
    }

    fn find(&self, id: &str) -> Option<Arc<Device>> {
        lock(&self.devices).get(id).cloned()
    }

    fn spawn(self: &Arc<Self>, work: impl FnOnce(&Arc<Inner>) + Send + 'static) -> io::Result<JoinHandle<()>> {
        let inner = self.clone();
        std::thread::Builder::new().stack_size(STACK_OF_A_THREAD).spawn(move || work(&inner))
    }

    fn stops_within(&self, wait: Duration) -> bool {
        let stopped = lock(&self.stopped);
        *self.stopping.wait_timeout_while(stopped, wait, |stopped| !*stopped).unwrap_or_else(PoisonError::into_inner).0
    }

    fn adopt(self: &Arc<Self>, known: KnownDevice, found: bool) -> io::Result<Arc<Device>> {
        let address = known
            .address
            .as_ref()
            .map(|address| if address.contains(':') { address.clone() } else { format!("{address}:{DEFAULT_PORT}") });
        let live = Live { address, state: State::new(known.channels), ..Live::default() };
        let device = Arc::new(Device { known, found, turns: Turns::default(), live: Mutex::new(live) });
        let polled = device.clone();
        let thread = self.spawn(move |inner| inner.poll(&polled))?;
        lock(&self.threads).push(thread);
        lock(&self.devices).insert(device.known.id.clone(), device.clone());
        Ok(device)
    }

    fn adopt_found(self: &Arc<Self>, id: String) -> Option<Arc<Device>> {
        let found = lock(&self.devices).values().filter(|device| device.found).count();
        if found == MOST_FOUND_DEVICES {
            self.crowd();
            return None;
        }
        match self.adopt(KnownDevice { id: id.clone(), ..KnownDevice::default() }, true) {
            Ok(device) => Some(device),
            Err(error) => {
                self.ignore(id, Error::NoThread(error.to_string()));
                None
            }
        }
    }

    fn listen(self: &Arc<Self>) {
        let mut pause = Duration::from_secs(1);
        while !self.stops_within(Duration::ZERO) {
            let failure = match Discovery::open() {
                Ok(discovery) => {
                    *lock(&self.multicast_failure) = None;
                    self.hear_everything(&discovery)
                }
                Err(error) => Some(error),
            };
            if let Some(error) = failure {
                *lock(&self.multicast_failure) = Some(error.to_string());
                self.stops_within(pause);
                pause = (pause * 2).min(LONGEST_PAUSE_BETWEEN_QUERIES);
            }
        }
    }

    fn hear_everything(self: &Arc<Self>, discovery: &Discovery) -> Option<io::Error> {
        let mut pause = Duration::from_secs(1);
        let mut next_query = Instant::now() + pause;
        while !self.stops_within(Duration::ZERO) {
            if Instant::now() >= next_query {
                if let Err(error) = discovery.ask() {
                    return Some(error);
                }
                pause = (pause * 2).min(LONGEST_PAUSE_BETWEEN_QUERIES);
                next_query = Instant::now() + pause;
            }
            match discovery.receive() {
                Ok(announcements) => announcements.into_iter().for_each(|announcement| self.hear(announcement)),
                Err(error) => return Some(error),
            }
        }
        None
    }

    fn hear(self: &Arc<Self>, announcement: Announcement) {
        let device = match self.find(&announcement.id) {
            Some(device) => device,
            None if !State::supports(&announcement.device_type) => {
                return self.ignore(announcement.id, Error::UnsupportedType(announcement.device_type));
            }
            None if announcement.encrypted() => return self.ignore(announcement.id, Error::KeyMissing),
            None => {
                let Some(device) = self.adopt_found(announcement.id.clone()) else { return };
                device
            }
        };

        let mut live = lock(&device.live);
        let has_fixed_address = device.known.address.is_some();
        let message = (announcement.sequence, announcement.body);
        let repeated = live.last_heard.as_ref() == Some(&message)
            && (has_fixed_address || live.address.as_ref() == Some(&announcement.address));
        if repeated {
            live.heard = true;
            self.settle(&device, &mut live);
            return self.alive(&device, &mut live);
        }
        match message.1.open(device.known.key.as_deref()) {
            Ok(fields) => {
                live.heard = true;
                if !has_fixed_address {
                    live.address = Some(announcement.address);
                }
                self.accept(&device, &mut live, Some(&announcement.device_type), fields);
                live.last_heard = live.problem.is_none().then_some(message);
            }
            Err(reason) => {
                live.address.get_or_insert(announcement.address);
                self.complain(&device, &mut live, reason);
            }
        }
    }

    fn poll(&self, device: &Device) {
        loop {
            if !std::mem::take(&mut lock(&device.live).heard) {
                self.refresh(device);
            }
            if self.stops_within(self.poll_interval) {
                return;
            }
        }
    }

    fn refresh(&self, device: &Device) {
        let turn = device.turns.take();
        let (address, wanted) = {
            let mut live = lock(&device.live);
            let Some(address) = live.address.clone() else { return self.miss(device, &mut live, Error::AddressUnknown) };
            let wanted = if device.known.key.is_none() { request("info", json!({})) } else { live.state.refresh() };
            (address, wanted)
        };
        let mut answer = send(device, &turn, &address, &wanted);
        let told_nothing = !matches!(answer, Ok(Some(_)) | Err(Error::Unreachable(_)));
        if told_nothing && device.known.key.is_some() && wanted.command != GET_STATE {
            answer = send(device, &turn, &address, &request(GET_STATE, json!({})));
        }

        let mut live = lock(&device.live);
        match answer {
            Ok(Some(fields)) => self.accept(device, &mut live, None, fields),
            Err(reason @ Error::Unreachable(_)) => self.miss(device, &mut live, reason),
            Err(reason) if reason.needs_the_operator() => self.complain(device, &mut live, reason),
            Err(reason @ Error::Refused(UNREADABLE_REQUEST)) => self.no_state(device, &mut live, reason),
            Ok(None) | Err(_) => self.no_state(device, &mut live, Error::StateOnlyOverMulticast),
        }
    }

    fn miss(&self, device: &Device, live: &mut Live, reason: Error) {
        live.failed_polls = live.failed_polls.saturating_add(1);
        if live.failed_polls >= FAILURES_UNTIL_OFFLINE && !matches!(live.presence, Presence::Offline(_)) {
            live.presence = Presence::Offline(reason.clone());
            live.last_heard = None;
            self.emit(Event::Offline { id: device.known.id.clone(), reason });
        }
    }

    fn no_state(&self, device: &Device, live: &mut Live, reason: Error) {
        self.alive(device, live);
        let knows_the_state_from_multicast = reason == Error::StateOnlyOverMulticast && live.reported.is_some();
        if live.problem.is_some() || knows_the_state_from_multicast {
            return;
        }
        live.polls_without_state += 1;
        if live.polls_without_state >= FAILURES_UNTIL_OFFLINE {
            self.complain(device, live, reason);
        }
    }

    fn change(&self, id: &str, change: &Change, given_up: impl Fn() -> bool) -> Result<(), Error> {
        let device = self.find(id).ok_or(Error::UnknownDevice)?;
        let turn = device.turns.take();
        turn.pause();
        if given_up() {
            return Err(Error::GivenUp);
        }
        let (address, wanted) = {
            let live = lock(&device.live);
            (live.address.clone().ok_or(Error::AddressUnknown)?, live.state.request(change)?)
        };
        let answer = send(&device, &turn, &address, &wanted)?;
        let mut live = lock(&device.live);
        self.accept(&device, &mut live, None, wanted.data);
        if let Some(fields) = answer {
            self.accept(&device, &mut live, None, fields);
        }
        Ok(())
    }

    fn accept(&self, device: &Device, live: &mut Live, device_type: Option<&str>, fields: Fields) {
        if let Err(reason) = live.state.update(device_type, fields) {
            return self.complain(device, live, reason);
        }
        let reading = live.state.reading();
        if !reading.channels.is_empty() {
            self.settle(device, live);
            if live.reported.as_ref() != Some(&reading) {
                live.reported = Some(reading.clone());
                self.emit(Event::Reported { id: device.known.id.clone(), reading });
            }
        }
        self.alive(device, live);
    }

    fn alive(&self, device: &Device, live: &mut Live) {
        live.failed_polls = 0;
        if !matches!(live.presence, Presence::Online) {
            live.presence = Presence::Online;
            self.emit(Event::Online { id: device.known.id.clone() });
        }
    }

    fn settle(&self, device: &Device, live: &mut Live) {
        live.polls_without_state = 0;
        if live.problem.take().is_some() {
            self.emit(Event::Solved { id: device.known.id.clone() });
        }
    }

    fn complain(&self, device: &Device, live: &mut Live, reason: Error) {
        if live.problem.as_ref() != Some(&reason) {
            live.problem = Some(reason.clone());
            self.emit(Event::Problem { id: device.known.id.clone(), reason });
        }
    }

    fn ignore(&self, id: String, reason: Error) {
        let mut ignored = lock(&self.ignored);
        if ignored.contains(&id) {
            return;
        }
        if ignored.len() == MOST_FOUND_DEVICES {
            return self.crowd();
        }
        ignored.insert(id.clone());
        self.emit(Event::Ignored { id, reason });
    }

    fn crowd(&self) {
        if !self.crowded.swap(true, Ordering::Relaxed) {
            self.emit(Event::Crowded);
        }
    }
}

fn send(device: &Device, turn: &Turn, address: &str, wanted: &Request) -> Result<Option<Fields>, Error> {
    turn.request(|| client::send(address, &device.known.id, device.known.key.as_deref(), wanted))
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use serde_json::Value;

    use super::*;

    const NOBODY: &str = "127.0.0.1:1";

    fn network(devices: Vec<KnownDevice>) -> (Network, Receiver<Event>) {
        let (sender, events) = channel();
        let settings = Settings { devices, poll_interval: Duration::from_secs(3600), multicast: false };
        (Network::start(settings, move |event| drop(sender.send(event))).unwrap(), events)
    }

    fn announcement(number: usize, encrypted: bool) -> Announcement {
        let state = r#"{"switch": "on"}"#.to_owned();
        let body = if encrypted { Body::Encrypted { data: state, iv: String::new() } } else { Body::Plain(Value::String(state)) };
        Announcement {
            id: format!("10{number:08}"),
            device_type: "diy_plug".into(),
            sequence: "1".into(),
            address: NOBODY.into(),
            body,
        }
    }

    #[test]
    fn a_crowd_of_strangers_is_cut_off_and_said_once() {
        for encrypted in [false, true] {
            let configured = KnownDevice { id: announcement(0, false).id, ..KnownDevice::default() };
            let (network, events) = network(vec![configured]);

            for number in 1..=3 * MOST_FOUND_DEVICES {
                network.inner.hear(announcement(number, encrypted));
            }
            network.inner.hear(announcement(0, false));
            network.stop();

            let events: Vec<_> = events.try_iter().collect();
            let known = network.inner.all().len() + lock(&network.inner.ignored).len();
            assert_eq!(known, 1 + MOST_FOUND_DEVICES);
            assert_eq!(events.iter().filter(|event| **event == Event::Crowded).count(), 1);
            assert!(events.iter().any(|event| matches!(event, Event::Reported { id, .. } if *id == announcement(0, false).id)));
        }
    }

    #[test]
    fn a_repeated_message_does_not_solve_the_problem_it_caused() {
        let (network, events) = network(Vec::new());
        let motor = r#"{"workMode": 2, "switches": []}"#.to_owned();
        for _ in 0..3 {
            let body = Body::Plain(Value::String(motor.clone()));
            network.inner.hear(Announcement { device_type: "multifun_switch".into(), body, ..announcement(1, false) });
        }
        network.stop();

        assert!(matches!(events.try_iter().collect::<Vec<_>>()[..], [Event::Problem { .. }]));
    }

    #[test]
    fn a_refusal_never_solves_a_problem() {
        let (network, events) = network(Vec::new());
        network.inner.hear(announcement(1, false));
        let device = network.inner.find(&announcement(1, false).id).unwrap();
        network.inner.complain(&device, &mut lock(&device.live), Error::KeyWrong);
        network.stop();
        events.try_iter().for_each(drop);

        network.inner.no_state(&device, &mut lock(&device.live), Error::Refused(UNREADABLE_REQUEST));
        network.inner.no_state(&device, &mut lock(&device.live), Error::StateOnlyOverMulticast);
        assert_eq!(events.try_iter().count(), 0);

        network.inner.hear(announcement(1, false));
        assert_eq!(events.try_iter().collect::<Vec<_>>(), [Event::Solved { id: announcement(1, false).id }]);
    }
}
