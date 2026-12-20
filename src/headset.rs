//! Reads the SteelSeries Arctis 7+ ChatMix wheel (and its battery) from the wireless dongle.
//!
//! The Arctis 7+ does not mix Game and Chat itself: the wheel only reports where it is, and the mixing is left to software (that is
//! why SteelSeries needs Sonar for it). The dongle answers a status request, `00 b0`, with
//!
//! | byte | meaning                                        |
//! |------|------------------------------------------------|
//! | 1    | 0x01: the headset is off (the dongle answers)  |
//! | 2    | battery, 0..=4                                 |
//! | 3    | 0x01: charging                                 |
//! | 4    | Game level the wheel allows, 0..=100           |
//! | 5    | Chat level the wheel allows, 0..=100           |
//!
//! (the protocol as HeadsetControl documents it in `steelseries_arctis_7_plus.hpp`; no code is taken from it, it is GPL-3.0). The
//! request only reads: nothing is written to the headset's
//! memory, so asking ten times a second is harmless. SteelSeries GG may run at the same time.

use std::time::Duration;

use hidapi::{HidApi, HidDevice};

use crate::shared::{Headset, Shared};

const STEELSERIES: u16 = 0x1038;

/// The Arctis 7+ family and the names they are shown by.
const MODELS: [(u16, &str); 4] =
    [(0x220e, "Arctis 7+"), (0x2212, "Arctis 7P+"), (0x2216, "Arctis 7X+"), (0x2236, "Arctis 7+ Destiny")];

/// The dongle's control interface.
const USAGE_PAGE: u16 = 0xffc0;
const USAGE: u16 = 0x0001;
const INTERFACE: i32 = 3;

const POLL: Duration = Duration::from_millis(100);
const LOOK_AGAIN: Duration = Duration::from_secs(3);

pub fn spawn(shared: Shared) {
    std::thread::Builder::new()
        .name("mixwheel-headset".into())
        .spawn(move || run(&shared))
        .expect("headset thread");
}

fn run(shared: &Shared) {
    let mut api = match HidApi::new() {
        Ok(a) => a,
        Err(e) => {
            log::error!("HID: {e}");
            return;
        }
    };
    loop {
        if shared.lock().stopped {
            return;
        }
        if shared.lock().config.use_wheel {
            let _ = api.refresh_devices();
            if let Some((device, name)) = open(&api) {
                log::info!("{name} found");
                follow(&device, name, shared);
                log::info!("{name} gone");
                shared.lock().headset = None;
            }
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

fn open(api: &HidApi) -> Option<(HidDevice, &'static str)> {
    let mut found: Vec<_> = api
        .device_list()
        .filter(|d| d.vendor_id() == STEELSERIES)
        .filter_map(|d| MODELS.iter().find(|(pid, _)| *pid == d.product_id()).map(|(_, name)| (d, *name)))
        .collect();
    // the control interface first: by its usage where Windows gives it, else by its number
    found.sort_by_key(|(d, _)| {
        if d.usage_page() == USAGE_PAGE && d.usage() == USAGE {
            0
        } else if d.interface_number() == INTERFACE {
            1
        } else {
            2
        }
    });
    found.into_iter().find_map(|(d, name)| {
        let usable = (d.usage_page() == USAGE_PAGE && d.usage() == USAGE) || d.interface_number() == INTERFACE;
        if !usable {
            return None;
        }
        d.open_device(api).ok().map(|dev| (dev, name))
    })
}

/// Asks for the status ten times a second until the dongle stops answering (unplugged) or the wheel is turned off in settings.
fn follow(device: &HidDevice, name: &str, shared: &Shared) {
    let mut buf = [0u8; 64];
    let mut misses = 0;
    loop {
        {
            let s = shared.lock();
            if s.stopped || !s.config.use_wheel {
                return;
            }
        }
        // (whatever the dongle sent on its own since is not the answer: let it go first)
        while matches!(device.read_timeout(&mut buf, 0), Ok(n) if n > 0) {}

        let answer = device.write(&[0x00, 0xb0]).and_then(|_| device.read_timeout(&mut buf, 300));
        match answer {
            Ok(n) if n >= 6 => {
                misses = 0;
                if let Some(h) = crate::arctis::parse(name, &buf[..n]) {
                    let mut s = shared.lock();
                    if s.headset.as_ref().is_none_or(|old| (old.game, old.chat, old.battery, old.charging) != (h.game, h.chat, h.battery, h.charging)) {
                        log::debug!("wheel: game {} chat {}", h.game, h.chat);
                    }
                    s.headset = Some(h);
                }
            }
            Ok(_) => misses += 1,
            Err(e) => {
                log::warn!("{name}: {e}");
                return;
            }
        }
        if misses > 30 {
            return;
        }
        std::thread::sleep(POLL);
    }
}
