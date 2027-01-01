//! Checks the earbud connection on a real PC and writes a log to send back.

#[cfg(windows)]
fn main() {
    probe::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The probe only runs on Windows.");
}

#[cfg(windows)]
mod probe {
    use std::fs::File;
    use std::io::Write;
    use std::time::{Duration, Instant};

    use nothing_tray::device_filter::{is_nothing_headset, pick_headset};
    use nothing_tray::protocol::{battery_request, StreamParser};
    use nothing_tray::win::bluetooth::{paired_devices, Link, Signal, Wait};

    const LOG: &str = "nothing-tray-probe.txt";
    const ATTEMPTS: u32 = 3;
    const LISTEN: Duration = Duration::from_secs(60);

    struct Log {
        file: Option<File>,
        start: Instant,
    }

    impl Log {
        fn line(&mut self, text: &str) {
            let line = format!("[{:6.2}] {text}", self.start.elapsed().as_secs_f32());
            println!("{line}");
            if let Some(file) = &mut self.file {
                let _ = writeln!(file, "{line}");
            }
        }
    }

    pub fn run() {
        let mut log = Log { file: File::create(LOG).ok(), start: Instant::now() };
        println!("Close Ear Web and Nothing Tray first. Connect the earbuds to this PC.\n");
        log.line(concat!("nothing-tray-probe ", env!("CARGO_PKG_VERSION")));
        check(&mut log);
        log.line("Done");
        match log.file {
            Some(_) => println!("\nPlease send back {LOG}. It is in the same folder as this program."),
            None => println!("\nCouldn't write {LOG}. Please copy the text above instead."),
        }
        println!("Press Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    fn check(log: &mut Log) {
        let devices = paired_devices();
        // Names of unrelated devices are private, so only count them.
        let others = devices.iter().filter(|d| !is_nothing_headset(&d.name)).count();
        log.line(&format!(
            "{} paired devices, {others} not recognised as Nothing or CMF audio",
            devices.len()
        ));
        let Some(headset) = pick_headset(devices) else {
            log.line(
                "No Nothing or CMF earbuds found. Tell us the name shown in Windows Bluetooth settings.",
            );
            return;
        };
        log.line(&format!("Using \"{}\", connected to Windows: {}", headset.name, headset.connected));

        for attempt in 1..=ATTEMPTS {
            log.line(&format!("Opening data channel, attempt {attempt}"));
            match Link::open(headset.address) {
                Ok(link) => {
                    log.line("Open");
                    return listen(log, &link);
                }
                Err(code) => log.line(&format!("Failed, Winsock error {code}")),
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    }

    fn listen(log: &mut Log, link: &Link) {
        let Ok(never) = Signal::new() else { return log.line("Couldn't create an event") };
        log.line(&format!("Battery request sent: {}", link.send(&battery_request(1))));
        println!(
            "\nFor the next minute: put one bud in the case, close the lid, open it, take the bud out.\n"
        );
        let mut parser = StreamParser::default();
        let start = Instant::now();
        while start.elapsed() < LISTEN {
            match link.wait(LISTEN.saturating_sub(start.elapsed()), &never) {
                Wait::Data(data) => {
                    parser.feed(&data);
                    while let Some(frame) = parser.next_frame() {
                        let detail = match frame.battery() {
                            Some(battery) => format!("{:02X?} {battery:?}", frame.payload),
                            // Other payloads could identify the earbuds or their owner.
                            None => format!("{} bytes", frame.payload.len()),
                        };
                        log.line(&format!("Received {:04X}: {detail}", frame.command));
                    }
                }
                Wait::Closed => return log.line("Connection closed"),
                Wait::TimedOut | Wait::Woken => {}
            }
        }
    }
}
