//! Background thread that owns the Bluetooth connection.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use windows::core::Result;

use super::bluetooth::{paired_devices, Link, Signal, Wait};
use crate::device_filter::pick_headset;
use crate::protocol::{battery_request, StreamParser};
use crate::state::{self, retry_delay, Event};

/// How often to look for a headset while none is connected.
const SEARCH_INTERVAL: Duration = Duration::from_secs(3);
/// Headsets push changes themselves. This covers pushes that never arrive.
const BATTERY_INTERVAL: Duration = Duration::from_secs(180);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// The data channel often isn't ready right after Windows connects, so early failures aren't shown.
const QUIET_FAILURES: u32 = 2;

enum Command {
    Pause,
    Resume,
}

pub struct Handle {
    commands: Sender<Command>,
    wake: Arc<Signal>,
}

impl Handle {
    /// Close the socket, report `Event::Released`, and stay off Bluetooth until `resume`.
    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn resume(&self) {
        self.send(Command::Resume);
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.wake.set();
    }
}

pub fn spawn(emit: impl Fn(Event) + Send + 'static) -> Result<Handle> {
    let (commands, receiver) = mpsc::channel();
    let wake = Arc::new(Signal::new()?);
    let worker = Worker { commands: receiver, wake: wake.clone(), emit };
    thread::spawn(move || worker.run());
    Ok(Handle { commands, wake })
}

enum SessionEnd {
    Interrupted,
    Failed { had_reading: bool },
}

/// The UI is gone, so the thread should end.
struct Stopped;

struct Worker<E> {
    commands: Receiver<Command>,
    wake: Arc<Signal>,
    emit: E,
}

impl<E: Fn(Event)> Worker<E> {
    fn run(&self) {
        let mut failures = 0;
        loop {
            let headset = pick_headset(paired_devices());
            (self.emit)(Event::Headset(headset.as_ref().map(|h| (h.name.clone(), h.address))));
            let outcome = match headset {
                Some(headset) if headset.connected => {
                    if failures == 0 {
                        (self.emit)(Event::Link(state::Link::Connecting));
                    }
                    match self.session(headset.address) {
                        SessionEnd::Interrupted => {
                            failures = 0;
                            self.hold()
                        }
                        SessionEnd::Failed { had_reading } => {
                            failures = if had_reading { 1 } else { failures + 1 };
                            (self.emit)(Event::Link(if failures > QUIET_FAILURES {
                                state::Link::Unavailable
                            } else {
                                state::Link::Connecting
                            }));
                            self.idle(retry_delay(failures))
                        }
                    }
                }
                _ => {
                    failures = 0;
                    (self.emit)(Event::Link(state::Link::Disconnected));
                    self.idle(SEARCH_INTERVAL)
                }
            };
            if outcome.is_err() {
                return;
            }
        }
    }

    /// Reads battery levels until the connection fails or a command arrives.
    fn session(&self, address: u64) -> SessionEnd {
        let mut had_reading = false;
        let Ok(link) = Link::open(address) else { return SessionEnd::Failed { had_reading } };
        let mut parser = StreamParser::default();
        for op_id in (1..=u8::MAX).cycle() {
            if !link.send(&battery_request(op_id)) {
                break;
            }
            let sent = Instant::now();
            let mut answered = false;
            loop {
                let limit = if answered { BATTERY_INTERVAL } else { REPLY_TIMEOUT };
                match link.wait(limit.saturating_sub(sent.elapsed()), &self.wake) {
                    Wait::Data(data) => {
                        parser.feed(&data);
                        while let Some(frame) = parser.next_frame() {
                            if let Some(battery) = frame.battery() {
                                answered = true;
                                had_reading = true;
                                (self.emit)(Event::Battery(battery));
                            }
                        }
                    }
                    Wait::Woken => match self.commands.try_recv() {
                        Ok(Command::Pause) | Err(TryRecvError::Disconnected) => {
                            return SessionEnd::Interrupted
                        }
                        // The signal was for a command already handled outside a session.
                        Ok(Command::Resume) | Err(TryRecvError::Empty) => {}
                    },
                    Wait::TimedOut if answered => break,
                    Wait::TimedOut | Wait::Closed => return SessionEnd::Failed { had_reading },
                }
            }
        }
        SessionEnd::Failed { had_reading }
    }

    fn idle(&self, delay: Duration) -> std::result::Result<(), Stopped> {
        match self.commands.recv_timeout(delay) {
            Ok(Command::Pause) => self.hold(),
            Ok(Command::Resume) | Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => Err(Stopped),
        }
    }

    /// Reports that the socket is closed, then does nothing until resumed.
    fn hold(&self) -> std::result::Result<(), Stopped> {
        (self.emit)(Event::Released);
        loop {
            match self.commands.recv() {
                Ok(Command::Resume) => return Ok(()),
                Ok(Command::Pause) => {}
                Err(_) => return Err(Stopped),
            }
        }
    }
}
