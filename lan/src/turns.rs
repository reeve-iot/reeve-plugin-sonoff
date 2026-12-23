use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::network::lock;

const PAUSE_BETWEEN_REQUESTS: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(crate) struct Turns {
    line: Mutex<Line>,
    moved: Condvar,
}

#[derive(Default)]
struct Line {
    next: u64,
    served: u64,
    last_request: Option<Instant>,
}

struct Ticket<'a> {
    turns: &'a Turns,
    number: u64,
}

pub(crate) struct Turn<'a> {
    turns: &'a Turns,
}

impl Turns {
    pub fn take(&self) -> Turn<'_> {
        self.queue().wait()
    }

    fn queue(&self) -> Ticket<'_> {
        let mut line = lock(&self.line);
        let number = line.next;
        line.next += 1;
        Ticket { turns: self, number }
    }
}

impl<'a> Ticket<'a> {
    fn wait(self) -> Turn<'a> {
        let line = lock(&self.turns.line);
        drop(self.turns.moved.wait_while(line, |line| line.served != self.number).unwrap_or_else(PoisonError::into_inner));
        Turn { turns: self.turns }
    }
}

impl Turn<'_> {
    pub fn pause(&self) {
        let last = lock(&self.turns.line).last_request;
        if let Some(rest) = last.and_then(|last| PAUSE_BETWEEN_REQUESTS.checked_sub(last.elapsed())) {
            std::thread::sleep(rest);
        }
    }

    pub fn request<T>(&self, send: impl FnOnce() -> T) -> T {
        self.pause();
        let answer = send();
        lock(&self.turns.line).last_request = Some(Instant::now());
        answer
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(&self.turns.line).served += 1;
        self.turns.moved.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_comes_first_is_served_first() {
        let turns = Turns::default();
        let served = Mutex::new(Vec::new());
        let first = turns.take();
        let waiting: Vec<_> = (1..=5).map(|number| (number, turns.queue())).collect();

        std::thread::scope(|threads| {
            for (number, ticket) in waiting.into_iter().rev() {
                let served = &served;
                threads.spawn(move || {
                    let _turn = ticket.wait();
                    served.lock().unwrap().push(number);
                });
            }
            drop(first);
        });

        assert_eq!(served.into_inner().unwrap(), [1, 2, 3, 4, 5]);
    }
}
