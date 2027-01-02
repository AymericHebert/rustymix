//! Reads the ChatMix wheel (and the battery) of a SteelSeries Arctis 7+ or Nova 7 from its wireless dongle.
//!
//! These headsets do not mix Game and Chat themselves: the wheel only reports where it is, and the mixing is left to software (that is
//! why SteelSeries needs Sonar for it). The dongle answers a status request, `00 b0`, with
//!
//! | byte | meaning                                        |
//! |------|------------------------------------------------|
//! | 1    | 0x01: the headset is off (the dongle answers)  |
//! | 2    | battery, 0..=4 or in percent (see `arctis.rs`) |
//! | 3    | 0x01: charging                                 |
//! | 4    | Game level the wheel allows, 0..=100           |
//! | 5    | Chat level the wheel allows, 0..=100           |
//!
//! (the protocol as HeadsetControl documents it in `steelseries_arctis_7_plus.hpp`; no code is taken from it, it is GPL-3.0. That
//! the Nova 7 answers the same is from BaseDeck, and was not tried on one). The
//! request only reads: nothing is written to the headset's
//! memory, so asking ten times a second is harmless. SteelSeries GG may run at the same time.

use std::time::Duration;

use hidapi::{HidApi, HidDevice};

use crate::arctis::{MODELS, Model};
use crate::shared::Shared;

const STEELSERIES: u16 = 0x1038;

/// The dongle's control interface.
const USAGE_PAGE: u16 = 0xffc0;
const USAGE: u16 = 0x0001;
const INTERFACE: i32 = 3;

const POLL: Duration = Duration::from_millis(100);
const LOOK_AGAIN: Duration = Duration::from_secs(3);

pub fn spawn(shared: Shared) {
    std::thread::Builder::new()
        .name("rustymix-headset".into())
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
            if let Some((device, model)) = open(&api) {
                let name = model.name;
                log::info!("{name} found");
                follow(&device, model, shared);
                log::info!("{name} gone");
                shared.lock().hear_headset(None);
            }
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}

fn open(api: &HidApi) -> Option<(HidDevice, &'static Model)> {
    let mut found: Vec<_> = api
        .device_list()
        .filter(|d| d.vendor_id() == STEELSERIES)
        .filter_map(|d| MODELS.iter().find(|m| m.id == d.product_id()).map(|m| (d, m)))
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
    found.into_iter().find_map(|(d, model)| {
        let usable = (d.usage_page() == USAGE_PAGE && d.usage() == USAGE) || d.interface_number() == INTERFACE;
        if !usable {
            return None;
        }
        d.open_device(api).ok().map(|dev| (dev, model))
    })
}

/// Asks for the status ten times a second until the dongle stops answering (unplugged) or the wheel is turned off in settings.
fn follow(device: &HidDevice, model: &Model, shared: &Shared) {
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
                if let Some(h) = crate::arctis::parse(model, &buf[..n]) {
                    let mut s = shared.lock();
                    if s.headset.as_ref().is_none_or(|old| (old.game, old.chat, old.battery, old.charging) != (h.game, h.chat, h.battery, h.charging)) {
                        log::debug!("wheel: game {} chat {}", h.game, h.chat);
                    }
                    s.hear_headset(Some(h));
                }
            }
            Ok(_) => misses += 1,
            Err(e) => {
                log::warn!("{}: {e}", model.name);
                return;
            }
        }
        if misses > 30 {
            return;
        }
        std::thread::sleep(POLL);
    }
}
