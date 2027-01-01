//! What the tray shows. Owned by the UI thread and updated by worker events.

use std::time::Duration;

use crate::icon::Glyph;
use crate::protocol::{Battery, Reading};

/// `NOTIFYICONDATAW::szTip` holds 128 UTF-16 units including the terminator.
const TOOLTIP_MAX: usize = 127;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Disconnected,
    Connecting,
    /// Windows is connected to the headset, but its data channel won't open or answer.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The paired headset being watched, as name and Bluetooth address.
    Headset(Option<(String, u64)>),
    Link(Link),
    Battery(Battery),
    /// The worker has closed its socket after a pause request.
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    Running,
    /// Waiting for the worker to close its socket.
    Releasing,
    Paused,
}

/// The case only reports while it holds a bud, so its last reading is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaseReading {
    pub address: u64,
    pub level: u8,
    pub time: u64,
}

pub struct State {
    headset: Option<(String, u64)>,
    link: Link,
    battery: Option<Battery>,
    case: Option<CaseReading>,
    pause: Pause,
}

impl State {
    pub fn new(case: Option<CaseReading>) -> Self {
        State { headset: None, link: Link::Disconnected, battery: None, case, pause: Pause::Running }
    }

    pub fn apply(&mut self, event: Event, now: u64) {
        match event {
            Event::Released => self.pause = Pause::Paused,
            // Sent before the worker saw the pause request.
            _ if self.pause != Pause::Running => {}
            Event::Headset(headset) => self.headset = headset,
            Event::Link(link) => {
                self.link = link;
                self.battery = None;
            }
            Event::Battery(battery) => {
                self.battery = Some(battery);
                if let (Some(case), Some((_, address))) = (battery.case, &self.headset) {
                    self.case = Some(CaseReading { address: *address, level: case.level, time: now });
                }
            }
        }
    }

    pub fn pause(&mut self) {
        self.pause = Pause::Releasing;
        self.battery = None;
    }

    pub fn resume(&mut self) {
        self.pause = Pause::Running;
        self.link = Link::Connecting;
    }

    pub fn pause_state(&self) -> Pause {
        self.pause
    }

    pub fn case(&self) -> Option<CaseReading> {
        self.case
    }

    pub fn title(&self) -> &str {
        self.headset.as_ref().map_or("Nothing Tray", |(name, _)| name)
    }

    pub fn status(&self, now: u64) -> String {
        match self.pause {
            Pause::Releasing => return "Releasing the earbuds for Ear Web".into(),
            Pause::Paused => return "Paused for Ear Web".into(),
            Pause::Running => {}
        }
        if let Some(battery) = &self.battery {
            return self.levels(battery, now);
        }
        match (&self.headset, self.link) {
            (None, _) => "No earbuds found. Check that Bluetooth is on and they're paired",
            (_, Link::Disconnected) => "Disconnected",
            (_, Link::Connecting) => "Connecting",
            (_, Link::Unavailable) => "Can't read battery. Another app may be using the earbuds",
        }
        .into()
    }

    fn levels(&self, battery: &Battery, now: u64) -> String {
        let mut parts = vec![];
        for (name, reading) in [
            ("Battery", battery.single),
            ("Left", battery.left),
            ("Right", battery.right),
            ("Case", battery.case),
        ] {
            if let Some(Reading { level, charging }) = reading {
                parts.push(format!("{name} {level}%{}", if charging { " charging" } else { "" }));
            }
        }
        if battery.case.is_none() && battery.single.is_none() {
            let address = self.headset.as_ref().map(|(_, address)| *address);
            if let Some(case) = self.case.filter(|case| Some(case.address) == address) {
                parts.push(format!("Case {}% ({})", case.level, age(now.saturating_sub(case.time))));
            }
        }
        if parts.is_empty() {
            return "No battery reading".into();
        }
        parts.join(", ")
    }

    pub fn tooltip(&self, now: u64) -> String {
        let status = self.status(now);
        let mut room = TOOLTIP_MAX.saturating_sub(status.encode_utf16().count() + 1);
        let title: String = self
            .title()
            .chars()
            .take_while(|c| {
                let fits = c.len_utf16() <= room;
                room = room.saturating_sub(c.len_utf16());
                fits
            })
            .collect();
        format!("{title}\n{status}")
    }

    pub fn glyph(&self) -> Glyph {
        if self.pause != Pause::Running {
            return Glyph::Paused;
        }
        let Some(battery) = &self.battery else { return Glyph::NoReading };
        let worn = [battery.single, battery.left, battery.right];
        match worn.iter().flatten().map(|r| r.level).min() {
            Some(percent) => Glyph::Level { percent, charging: worn.iter().flatten().any(|r| r.charging) },
            None => Glyph::NoReading,
        }
    }
}

impl CaseReading {
    pub fn parse(text: &str) -> Option<Self> {
        let field = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find(|(k, _)| *k == key)?
                .1
                .parse::<u64>()
                .ok()
        };
        let level = field("level").filter(|level| *level <= 100)? as u8;
        Some(CaseReading { address: field("address")?, level, time: field("time")? })
    }

    pub fn serialize(&self) -> String {
        format!("address={}\nlevel={}\ntime={}\n", self.address, self.level, self.time)
    }
}

fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "just now".into(),
        60..3600 => format!("{}m ago", seconds / 60),
        3600..86400 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

/// How long to wait before trying a connected headset's data channel again.
pub fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs((3 << failures.saturating_sub(1).min(5)).min(60))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAR: u64 = 0xA1;

    fn reading(level: u8, charging: bool) -> Option<Reading> {
        Some(Reading { level, charging })
    }

    fn connected(case: Option<CaseReading>, battery: Battery, now: u64) -> State {
        let mut state = State::new(case);
        state.apply(Event::Headset(Some(("Nothing Ear (a)".into(), EAR))), now);
        state.apply(Event::Battery(battery), now);
        state
    }

    fn buds(left: u8, right: u8) -> Battery {
        Battery { left: reading(left, false), right: reading(right, false), ..Default::default() }
    }

    #[test]
    fn shows_every_reading_including_an_empty_case() {
        let battery = Battery { right: reading(80, true), case: reading(0, false), ..buds(85, 0) };
        let state = connected(None, battery, 1000);
        assert_eq!(state.status(1000), "Left 85%, Right 80% charging, Case 0%");
        assert_eq!(state.tooltip(1000), "Nothing Ear (a)\nLeft 85%, Right 80% charging, Case 0%");
    }

    #[test]
    fn icon_shows_the_lowest_bud_and_any_bud_charging() {
        let battery = Battery { left: reading(85, true), case: reading(5, false), ..buds(0, 80) };
        assert_eq!(connected(None, battery, 0).glyph(), Glyph::Level { percent: 80, charging: true });
    }

    #[test]
    fn single_unit_headsets_show_one_battery_and_no_case() {
        let case = CaseReading { address: EAR, level: 60, time: 0 };
        let state = connected(Some(case), Battery { single: reading(65, false), ..Default::default() }, 0);
        assert_eq!(state.status(0), "Battery 65%");
        assert_eq!(state.glyph(), Glyph::Level { percent: 65, charging: false });
    }

    #[test]
    fn missing_case_falls_back_to_the_last_reading_with_its_age() {
        let battery = Battery { case: reading(60, false), ..buds(90, 90) };
        let mut state = connected(None, battery, 1000);
        state.apply(Event::Battery(buds(90, 88)), 1300);
        assert_eq!(state.status(1300), "Left 90%, Right 88%, Case 60% (5m ago)");
    }

    #[test]
    fn last_case_reading_is_not_shown_for_another_headset() {
        let other = CaseReading { address: 0xB2, level: 60, time: 1000 };
        assert_eq!(connected(Some(other), buds(90, 90), 1000).status(1000), "Left 90%, Right 90%");
    }

    #[test]
    fn a_clock_that_moved_backwards_does_not_underflow() {
        let case = CaseReading { address: EAR, level: 60, time: 5000 };
        assert_eq!(
            connected(Some(case), buds(90, 90), 1000).status(1000),
            "Left 90%, Right 90%, Case 60% (just now)"
        );
    }

    #[test]
    fn age_uses_the_largest_whole_unit() {
        for (seconds, text) in [(59, "just now"), (60, "1m ago"), (3600, "1h ago"), (86400, "1d ago")] {
            assert_eq!(age(seconds), text);
        }
    }

    #[test]
    fn losing_the_link_clears_the_battery() {
        let mut state = connected(None, buds(90, 90), 0);
        state.apply(Event::Link(Link::Disconnected), 0);
        assert_eq!(state.status(0), "Disconnected");
        assert_eq!(state.glyph(), Glyph::NoReading);
    }

    #[test]
    fn link_problems_are_explained() {
        let mut state = State::new(None);
        assert_eq!(state.title(), "Nothing Tray");
        assert_eq!(state.status(0), "No earbuds found. Check that Bluetooth is on and they're paired");
        state.apply(Event::Headset(Some(("CMF Buds".into(), EAR))), 0);
        state.apply(Event::Link(Link::Unavailable), 0);
        assert_eq!(state.title(), "CMF Buds");
        assert_eq!(state.status(0), "Can't read battery. Another app may be using the earbuds");
    }

    #[test]
    fn pausing_waits_for_release_and_ignores_late_worker_events() {
        let mut state = connected(None, buds(90, 90), 0);
        state.pause();
        assert_eq!(state.pause_state(), Pause::Releasing);
        state.apply(Event::Battery(buds(50, 50)), 0);
        state.apply(Event::Link(Link::Connecting), 0);
        assert_eq!(state.pause_state(), Pause::Releasing);
        state.apply(Event::Released, 0);
        assert_eq!(state.pause_state(), Pause::Paused);
        assert_eq!(state.status(0), "Paused for Ear Web");
        assert_eq!(state.glyph(), Glyph::Paused);
    }

    #[test]
    fn resuming_reconnects_without_showing_old_levels() {
        let mut state = connected(None, buds(90, 90), 0);
        state.pause();
        state.apply(Event::Battery(buds(50, 50)), 0);
        state.apply(Event::Released, 0);
        state.resume();
        assert_eq!(state.pause_state(), Pause::Running);
        assert_eq!(state.status(0), "Connecting");
    }

    #[test]
    fn long_names_keep_the_tooltip_within_the_windows_limit() {
        let mut state = State::new(None);
        state.apply(Event::Headset(Some(("🎧".repeat(100), EAR))), 0);
        state.apply(Event::Battery(buds(85, 80)), 0);
        let tooltip = state.tooltip(0);
        assert!(tooltip.encode_utf16().count() <= TOOLTIP_MAX);
        assert!(tooltip.ends_with("Left 85%, Right 80%"), "{tooltip}");
    }

    #[test]
    fn case_reading_survives_a_round_trip() {
        let case = CaseReading { address: 0xA1B2C3D4E5F6, level: 64, time: 1_700_000_000 };
        assert_eq!(CaseReading::parse(&case.serialize()), Some(case));
        for bad in ["", "garbage", "address=1\nlevel=101\ntime=5\n", "level=50\ntime=5\n"] {
            assert_eq!(CaseReading::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn retries_back_off_to_a_minute() {
        let seconds: Vec<u64> = [1, 2, 3, 4, 5, 6, 99].map(|n| retry_delay(n).as_secs()).into();
        assert_eq!(seconds, [3, 6, 12, 24, 48, 60, 60]);
    }
}
