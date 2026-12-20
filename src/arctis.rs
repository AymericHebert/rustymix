//! The Arctis 7+ dongle's status answer (see `headset.rs`). Pure, so it is tested on any machine.

use crate::model::Balance;
use crate::shared::Headset;

/// `None` if its numbers cannot be a status (another report).
pub fn parse(name: &str, data: &[u8]) -> Option<Headset> {
    if data.len() < 6 {
        return None;
    }
    let (game, chat) = (data[4], data[5]);
    Balance::from_headset(game, chat)?;
    let off = data[1] == 0x01;
    Some(Headset {
        name: name.to_string(),
        game,
        chat,
        battery: (!off && data[2] <= 4).then(|| data[2] * 25),
        charging: !off && data[3] == 0x01,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_with_the_wheel_toward_chat() {
        let h = parse("Arctis 7+", &[0xb0, 0x03, 0x03, 0x00, 0x28, 0x64, 0, 0]).unwrap();
        assert_eq!((h.game, h.chat), (40, 100));
        assert_eq!(h.battery, Some(75));
        assert!(!h.charging);
    }

    #[test]
    fn with_the_headset_off_the_wheel_still_counts_but_the_battery_does_not() {
        let h = parse("Arctis 7+", &[0xb0, 0x01, 0x00, 0x00, 0x64, 0x64]).unwrap();
        assert_eq!((h.game, h.chat, h.battery), (100, 100, None));
    }

    #[test]
    fn other_reports_are_not_statuses() {
        assert!(parse("x", &[0xb0, 0x03, 0x04]).is_none());
        assert!(parse("x", &[0x33, 0x00, 0x00, 0x00, 0xff, 0x10]).is_none());
        assert!(parse("x", &[0x33, 0x00, 0x00, 0x00, 0x00, 0x00]).is_none());
    }
}
