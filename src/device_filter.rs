#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub address: u64,
    pub connected: bool,
}

pub fn is_nothing_headset(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    let branded = name.contains("nothing") || name.contains("cmf");
    let audio = ["ear", "buds", "headphone", "neckband"].iter().any(|word| name.contains(word));
    // Some models advertise without the brand, as "Ear (1)".
    (branded && audio) || name.starts_with("ear (")
}

/// The connected Nothing headset, or any paired one if none is connected.
pub fn pick_headset(devices: Vec<Device>) -> Option<Device> {
    devices.into_iter().filter(|d| is_nothing_headset(&d.name)).max_by_key(|d| d.connected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, address: u64, connected: bool) -> Device {
        Device { name: name.into(), address, connected }
    }

    #[test]
    fn accepts_nothing_and_cmf_audio_names() {
        for name in [
            "Nothing Ear (a)",
            "Nothing Ear",
            "Nothing Headphone (1)",
            "CMF Buds Pro 2",
            "CMF Neckband Pro",
            "Ear (1)",
            "ear (stick)",
        ] {
            assert!(is_nothing_headset(name), "{name}");
        }
    }

    #[test]
    fn rejects_everything_else() {
        for name in [
            "Apple EarPods",
            "EarFun Air Pro 3",
            "Galaxy Buds2 Pro",
            "Gear S3",
            "Nothing Phone (2)",
            "CMF Watch Pro",
        ] {
            assert!(!is_nothing_headset(name), "{name}");
        }
    }

    #[test]
    fn prefers_the_connected_headset() {
        let picked = pick_headset(vec![
            device("EarFun Air Pro 3", 1, true),
            device("Ear (1)", 2, false),
            device("Nothing Ear (a)", 3, true),
        ]);
        assert_eq!(picked.unwrap().address, 3);
    }

    #[test]
    fn falls_back_to_a_disconnected_headset() {
        let picked = pick_headset(vec![device("AirPods", 1, true), device("CMF Buds", 42, false)]);
        assert_eq!(picked.unwrap().address, 42);
    }
}
