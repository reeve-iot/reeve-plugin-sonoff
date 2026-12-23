use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::announcement::{Announcement, DEFAULT_PORT};
use crate::client;
use crate::discovery::Discovery;
use crate::state::{Change, Reading, Request, State, request};
use crate::{Error, Fields};

const PAUSE_BETWEEN_REQUESTS: Duration = Duration::from_millis(200);
const LONGEST_PAUSE_BETWEEN_QUERIES: Duration = Duration::from_secs(60);
const FAILURES_UNTIL_OFFLINE: u8 = 3;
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
}

pub struct Network {
    inner: Arc<Inner>,
}

impl Network {
    pub fn start(settings: Settings, sink: impl Fn(Event) + Send + Sync + 'static) -> Network {
        let inner = Arc::new(Inner {
            devices: Mutex::default(),
            ignored: Mutex::default(),
            threads: Mutex::default(),
            multicast_failure: Mutex::default(),
            stopped: Mutex::new(false),
            stopping: Condvar::new(),
            poll_interval: settings.poll_interval,
            sink: Box::new(sink),
        });
        for device in settings.devices {
            inner.adopt(device);
        }
        if settings.multicast {
            inner.spawn(Inner::listen);
        }
        Network { inner }
    }

    pub fn change(&self, id: &str, change: &Change) -> Result<(), Error> {
        self.inner.change(id, change)
    }

    pub fn repeat_reports(&self) {
        for device in self.inner.all() {
            let live = lock(&device.live);
            if let Some(reading) = &live.reported {
                self.inner.emit(Event::Reported { id: device.known.id.clone(), reading: reading.clone() });
            }
            if live.online == Some(true) {
                self.inner.emit(Event::Online { id: device.known.id.clone() });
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
        lock(&self.inner.multicast_failure).clone()
    }

    pub fn stop(&self) {
        *lock(&self.inner.stopped) = true;
        self.inner.stopping.notify_all();
        let threads = std::mem::take(&mut *lock(&self.inner.threads));
        for thread in threads {
            let _ = thread.join();
        }
    }
}

struct Device {
    known: KnownDevice,
    turn: Mutex<Option<Instant>>,
    live: Mutex<Live>,
}

#[derive(Default)]
struct Live {
    address: Option<String>,
    sequence: Option<String>,
    state: State,
    reported: Option<Reading>,
    heard: bool,
    online: Option<bool>,
    failed_polls: u8,
    polls_without_state: u8,
    problem: Option<Error>,
}

struct Inner {
    devices: Mutex<HashMap<String, Arc<Device>>>,
    ignored: Mutex<HashSet<String>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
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

    fn spawn(self: &Arc<Self>, work: impl FnOnce(&Arc<Inner>) + Send + 'static) {
        let inner = self.clone();
        lock(&self.threads).push(std::thread::spawn(move || work(&inner)));
    }

    fn stops_within(&self, wait: Duration) -> bool {
        let stopped = lock(&self.stopped);
        *self.stopping.wait_timeout_while(stopped, wait, |stopped| !*stopped).unwrap_or_else(PoisonError::into_inner).0
    }

    fn adopt(self: &Arc<Self>, known: KnownDevice) -> Arc<Device> {
        let address = known
            .address
            .as_ref()
            .map(|address| if address.contains(':') { address.clone() } else { format!("{address}:{DEFAULT_PORT}") });
        let live = Live { address, state: State::new(known.channels), ..Live::default() };
        let device = Arc::new(Device { known, turn: Mutex::default(), live: Mutex::new(live) });
        lock(&self.devices).insert(device.known.id.clone(), device.clone());
        let polled = device.clone();
        self.spawn(move |inner| inner.poll(&polled));
        device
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

    fn hear_everything(self: &Arc<Self>, discovery: &Discovery) -> Option<std::io::Error> {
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
            None => self.adopt(KnownDevice { id: announcement.id.clone(), ..KnownDevice::default() }),
        };

        let mut live = lock(&device.live);
        let has_fixed_address = device.known.address.is_some();
        let repeated = live.sequence.as_ref() == Some(&announcement.sequence)
            && (has_fixed_address || live.address.as_ref() == Some(&announcement.address));
        if repeated {
            live.heard = true;
            return self.alive(&device, &mut live);
        }
        match announcement.open(device.known.key.as_deref()) {
            Ok(fields) => {
                live.heard = true;
                live.sequence = Some(announcement.sequence);
                if !has_fixed_address {
                    live.address = Some(announcement.address);
                }
                self.accept(&device, &mut live, Some(&announcement.device_type), fields);
            }
            Err(reason) => self.complain(&device, &mut live, reason),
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
        let mut turn = lock(&device.turn);
        let (address, wanted) = {
            let live = lock(&device.live);
            let Some(address) = live.address.clone() else { return };
            let wanted = if device.known.key.is_none() { request("info", json!({})) } else { live.state.refresh() };
            (address, wanted)
        };
        let answer = self.send(device, &mut turn, &address, &wanted);

        let mut live = lock(&device.live);
        match answer {
            Ok(Some(fields)) => self.accept(device, &mut live, None, fields),
            Err(Error::Unreachable(reason)) => {
                live.failed_polls = live.failed_polls.saturating_add(1);
                if live.failed_polls >= FAILURES_UNTIL_OFFLINE && live.online != Some(false) {
                    live.online = Some(false);
                    self.emit(Event::Offline { id: device.known.id.clone(), reason: Error::Unreachable(reason) });
                }
            }
            Err(reason) if reason.needs_the_operator() => self.complain(device, &mut live, reason),
            Err(reason @ Error::Refused(UNREADABLE_REQUEST)) => self.no_state(device, &mut live, reason),
            Ok(None) | Err(_) => self.no_state(device, &mut live, Error::StateOnlyOverMulticast),
        }
    }

    fn no_state(&self, device: &Device, live: &mut Live, reason: Error) {
        self.alive(device, live);
        if live.reported.is_some() {
            self.settle(device, live);
        } else if live.problem.is_none() {
            live.polls_without_state += 1;
            if live.polls_without_state == FAILURES_UNTIL_OFFLINE {
                self.complain(device, live, reason);
            }
        }
    }

    fn change(&self, id: &str, change: &Change) -> Result<(), Error> {
        let device = self.find(id).ok_or(Error::UnknownDevice)?;
        let mut turn = lock(&device.turn);
        let (address, wanted) = {
            let live = lock(&device.live);
            (live.address.clone().ok_or(Error::AddressUnknown)?, live.state.request(change)?)
        };
        let answer = self.send(&device, &mut turn, &address, &wanted)?;
        let mut live = lock(&device.live);
        self.accept(&device, &mut live, None, wanted.data);
        if let Some(fields) = answer {
            self.accept(&device, &mut live, None, fields);
        }
        Ok(())
    }

    fn send(
        &self,
        device: &Device,
        turn: &mut Option<Instant>,
        address: &str,
        wanted: &Request,
    ) -> Result<Option<Fields>, Error> {
        if let Some(rest) = turn.and_then(|last| PAUSE_BETWEEN_REQUESTS.checked_sub(last.elapsed())) {
            std::thread::sleep(rest);
        }
        let known = &device.known;
        let answer = client::send(address, &known.id, known.key.as_deref(), wanted);
        *turn = Some(Instant::now());
        answer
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
        if live.online != Some(true) {
            live.online = Some(true);
            self.emit(Event::Online { id: device.known.id.clone() });
        }
    }

    fn settle(&self, device: &Device, live: &mut Live) {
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
        if lock(&self.ignored).insert(id.clone()) {
            self.emit(Event::Ignored { id, reason });
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
