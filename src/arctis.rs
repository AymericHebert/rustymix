//! The status answer of the Arctis 7+ and Nova 7 dongles (see `headset.rs`). Pure, so it is tested on any machine.

use crate::model::Balance;
use crate::shared::Headset;

/// How a headset tells its battery.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Battery {
    Quarters,
    Percent,
    /// Nobody has published which.
    Unknown,
}

pub struct Model {
    pub id: u16,
    pub name: &'static str,
    battery: Battery,
    nova: bool,
}

const fn plus(id: u16, name: &'static str) -> Model {
    Model { id, name, battery: Battery::Quarters, nova: false }
}
const fn nova(id: u16, name: &'static str, battery: Battery) -> Model {
    Model { id, name, battery, nova: true }
}

/// The dongles of the headsets with a wheel that answer like this, by their USB product number. (The Nova 7P has no wheel.)
pub const MODELS: [Model; 16] = [
    plus(0x220e, "Arctis 7+"),
    plus(0x2212, "Arctis 7P+"),
    plus(0x2216, "Arctis 7X+"),
    plus(0x2236, "Arctis 7+ Destiny"),
    nova(0x2202, "Arctis Nova 7", Battery::Quarters),
    nova(0x2206, "Arctis Nova 7X", Battery::Quarters),
    nova(0x223a, "Arctis Nova 7 Diablo IV", Battery::Quarters),
    nova(0x227a, "Arctis Nova 7 World of Warcraft", Battery::Quarters),
    nova(0x2258, "Arctis Nova 7X", Battery::Unknown),
    nova(0x227e, "Arctis Nova 7 Gen 2", Battery::Percent),
    nova(0x229e, "Arctis Nova 7X Gen 2", Battery::Percent),
    // the first generation after its update of January 2026
    nova(0x22a1, "Arctis Nova 7", Battery::Percent),
    nova(0x22a5, "Arctis Nova 7X", Battery::Percent),
    nova(0x22a9, "Arctis Nova 7 Diablo IV", Battery::Percent),
    nova(0x22ab, "Arctis Nova 7 World of Warcraft", Battery::Percent),
    nova(0x22ad, "Arctis Nova 7X", Battery::Percent),
];

/// `None` if its numbers cannot be a status (another report).
pub fn parse(model: &Model, data: &[u8]) -> Option<Headset> {
    if data.len() < 6 {
        return None;
    }
    let off = if model.nova { data[1] <= 0x02 } else { data[1] == 0x01 };
    let (mut game, mut chat) = (data[4], data[5]);
    if model.nova && off {
        // (what it says of the wheel then means nothing)
        if data[0] != 0xb0 {
            return None;
        }
        (game, chat) = (100, 100);
    }
    Balance::from_headset(game, chat)?;
    let battery = match model.battery {
        _ if off => None,
        Battery::Quarters => (data[2] <= 4).then(|| data[2] * 25),
        Battery::Percent => Some(data[2]).filter(|v| *v <= 100),
        Battery::Unknown => None,
    };
    Some(Headset { name: model.name.into(), game, chat, battery, charging: !off && data[3] == 0x01 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(id: u16) -> &'static Model {
        MODELS.iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn a_status_with_the_wheel_toward_chat() {
        let h = parse(&MODELS[0], &[0xb0, 0x03, 0x03, 0x00, 0x28, 0x64, 0, 0]).unwrap();
        assert_eq!((h.game, h.chat), (40, 100));
        assert_eq!(h.battery, Some(75));
        assert!(!h.charging);
    }

    #[test]
    fn with_the_headset_off_the_wheel_still_counts_but_the_battery_does_not() {
        let h = parse(&MODELS[0], &[0xb0, 0x01, 0x00, 0x00, 0x64, 0x64]).unwrap();
        assert_eq!((h.game, h.chat, h.battery), (100, 100, None));
    }

    #[test]
    fn other_reports_are_not_statuses() {
        assert!(parse(&MODELS[0], &[0xb0, 0x03, 0x04]).is_none());
        assert!(parse(&MODELS[0], &[0x33, 0x00, 0x00, 0x00, 0xff, 0x10]).is_none());
        assert!(parse(&MODELS[0], &[0x33, 0x00, 0x00, 0x00, 0x00, 0x00]).is_none());
    }

    #[test]
    fn a_nova_7_of_each_generation() {
        let first = parse(of(0x2202), &[0xb0, 0x03, 0x04, 0x00, 0x64, 0x32, 9, 9]).unwrap();
        assert_eq!((first.game, first.chat, first.battery, first.charging), (100, 50, Some(100), false));
        let second = parse(of(0x227e), &[0xb0, 0x03, 0x57, 0x01, 0x64, 0x64]).unwrap();
        assert_eq!((second.battery, second.charging), (Some(87), true));
        let off = parse(of(0x227e), &[0xb0, 0x02, 0x57, 0x00, 0x00, 0x00]).unwrap();
        assert_eq!((off.game, off.chat, off.battery), (100, 100, None));
        assert_eq!(parse(of(0x2258), &[0xb0, 0x03, 0x03, 0x00, 0x64, 0x64]).unwrap().battery, None);
    }
}
