mod crypt;
mod device;
mod mdns;
mod web;

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::Value;

use device::Device;
pub use device::{Answers, Kind, Options, Received};
use mdns::Announcer;

pub struct Simulator {
    shared: Arc<Shared>,
    port: u16,
    threads: Vec<JoinHandle<()>>,
}

struct Shared {
    device: Mutex<Device>,
    handled: Condvar,
    announcer: Option<Announcer>,
    stopped: AtomicBool,
    holding: Mutex<bool>,
    released: Condvar,
}

impl Simulator {
    pub fn start(options: Options) -> io::Result<Simulator> {
        let server = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, options.port))?;
        let port = server.local_addr()?.port();
        let announcer = if options.multicast { Some(Announcer::open(&options.id, port)?) } else { None };
        let shared = Arc::new(Shared {
            device: Mutex::new(Device::new(options)),
            handled: Condvar::new(),
            announcer,
            stopped: AtomicBool::new(false),
            holding: Mutex::new(false),
            released: Condvar::new(),
        });
        shared.announce();

        let web = shared.clone();
        let mut threads = vec![std::thread::spawn(move || web::serve(&server, &web))];
        if shared.announcer.is_some() {
            let answering = shared.clone();
            threads.push(std::thread::spawn(move || answering.answer_queries()));
        }
        Ok(Simulator { shared, port, threads })
    }

    pub fn address(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn state(&self) -> Value {
        self.shared.device.lock().unwrap().state()
    }

    pub fn set(&self, name: &str, value: Value) {
        self.shared.device.lock().unwrap().set(name, value);
        self.shared.announce();
    }

    pub fn cut_the_power(&self, name: &str, value_after_the_start: Value) {
        self.shared.device.lock().unwrap().restart(name, value_after_the_start);
        self.shared.announce();
    }

    pub fn pair_again(&self, key: &str) {
        self.shared.device.lock().unwrap().pair(key);
        self.shared.announce();
    }

    pub fn hold_answers(&self) {
        *self.shared.holding.lock().unwrap() = true;
    }

    pub fn release_answers(&self) {
        *self.shared.holding.lock().unwrap() = false;
        self.shared.released.notify_all();
    }

    pub fn received(&self) -> Vec<Received> {
        self.shared.device.lock().unwrap().received()
    }

    pub fn wait_for(&self, command: &str, patience: Duration) -> Option<Received> {
        let find = |device: &Device| device.received().into_iter().find(|received| received.command == command);
        let device = self.shared.device.lock().unwrap();
        let (device, _) = self.shared.handled.wait_timeout_while(device, patience, |device| find(device).is_none()).unwrap();
        find(&device)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::SeqCst);
        self.release_answers();
        let _ = TcpStream::connect(self.address());
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn wait_for_the_release(&self) {
        let holding = self.holding.lock().unwrap();
        drop(self.released.wait_while(holding, |holding| *holding).unwrap());
    }

    fn sequence(&self) -> u64 {
        self.device.lock().unwrap().sequence()
    }

    fn announce(&self) {
        if let Some(announcer) = &self.announcer {
            announcer.announce(&self.device.lock().unwrap().text_record());
        }
    }

    fn answer_queries(&self) {
        let announcer = self.announcer.as_ref().expect("only an announcing device answers queries");
        while !self.stopped() {
            if announcer.was_asked() {
                self.announce();
            }
        }
    }
}
