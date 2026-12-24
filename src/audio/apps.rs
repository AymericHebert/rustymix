//! One capture, one DSP state and one output per playing process. Without a bus the copy replaces the app on the device
//! it already plays on, and `Report::veil` names the processes to hide. With a bus keep the renderer silent until Windows
//! actually shows the app playing there, even if routing reported success.
use super::{Session, bridge::Bridge, loopback, program_name};
use crate::{
    model::{Balance, Config},
    streams::{Decisions, Owner, Path, Route, classify},
    studio::{MIC, Patch},
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::AudioSessionStateActive;

/// A paused app keeps its processing this long, so that it resumes already processed.
const LINGER: Duration = Duration::from_secs(30);
/// How long after a stream fails (a device changing its format, say) to try again.
const RETRY: Duration = Duration::from_secs(3);

struct Active {
    key: String,
    strip: usize,
    bridge: Bridge,
    since: Instant,
}

#[derive(Default)]
pub struct Apps {
    active: HashMap<u32, Active>,
    parents: HashMap<u32, u32>,
}
#[derive(Default)]
pub struct Report {
    pub decisions: Decisions,
    pub rows: [Vec<crate::shared::StreamRow>; MIC],
    pub live: [usize; MIC],
    /// Processes whose own sound is to be hidden: their processed copy is playing.
    pub veil: HashSet<u32>,
}
impl Apps {
    pub fn update(
        &mut self,
        config: &Config,
        balance: Balance,
        sessions: &HashMap<String, Session>,
        patches: &[Option<Patch>; MIC],
        rescan: bool,
    ) -> Report {
        let mut report = Report::default();
        if patches.iter().all(Option::is_none) {
            self.active.clear();
            self.parents.clear();
            return report;
        }
        if rescan || self.parents.is_empty() {
            self.parents = loopback::parents().unwrap_or_default();
        }
        let mut owners = Vec::new();
        let mut muted = HashSet::new();
        for s in sessions.values() {
            let active = unsafe { s.control.GetState() }.ok() == Some(AudioSessionStateActive);
            let lingers = self.active.contains_key(&s.pid) && s.played.is_some_and(|t| t.elapsed() < LINGER);
            if s.pid == 0 || !(active || lingers) {
                continue;
            }
            if !unsafe { s.volume.GetMute() }.is_ok_and(|v| !v.as_bool()) {
                muted.insert(s.pid);
            }
            owners.push(Owner { pid: s.pid, key: s.key.clone(), endpoint: s.endpoint.clone(), unique: s.unique, active });
        }
        // Stable admission order. Keep the opt-in experiment bounded even on a
        // machine with many active audio clients.
        owners.sort_by_key(|s| s.pid);
        let mut keep = HashSet::new();
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for owner in &owners {
            let pid = owner.pid;
            let key = &owner.key;
            let i = config.category_of(key).index();
            let Some(patch) = &patches[i] else { continue };
            // Without a bus the copy plays where the app does.
            let patch = if patch.from.is_empty() {
                &Patch { from: String::new(), to: owner.endpoint.clone() }
            } else {
                patch
            };
            if !seen.insert(pid) {
                continue;
            }
            let mut row = crate::shared::StreamRow { key: key.clone(), pid, peak: 0., state: String::new() };
            let result = classify(pid, &owners, &self.parents, std::process::id(), &patch.from).and_then(|path| {
                if keep.len() >= 8 {
                    return Err("Eight active streams already");
                }
                if (rescan || !self.active.contains_key(&pid)) && program_name(pid).as_ref() != Some(key) {
                    return Err("Process changed");
                }
                Ok(path)
            });
            match result {
                Err(reason) => {
                    report.decisions.report(key, Route::Direct);
                    row.state = reason.into();
                }
                Ok(path) => {
                    keep.insert(pid);
                    if self.active.get(&pid).is_some_and(|a| {
                        a.key != *key
                            || a.strip != i
                            || a.bridge.patch != *patch
                            || (a.since.elapsed() > RETRY && a.bridge.failed() && !a.bridge.hopeless())
                    }) {
                        self.active.remove(&pid);
                    }
                    let Active { bridge, .. } = self.active.entry(pid).or_insert_with(|| Active {
                        key: key.clone(),
                        strip: i,
                        bridge: Bridge::for_app(i, patch.clone(), &config.studio.strips[i], pid),
                        since: Instant::now(),
                    });
                    let silent = muted.contains(&pid) || config.session_level(key, balance) <= 0.;
                    let (ready, peak, error) = bridge.app_update(&config.studio.strips[i]);
                    let route = if error.is_some() || path == Path::Insert {
                        Route::Direct
                    } else if ready {
                        Route::Bus
                    } else {
                        Route::Hold
                    };
                    report.decisions.report(key, route);
                    row.peak = peak;
                    if ready && path == Path::Insert && error.is_none() {
                        report.veil.insert(pid);
                        report.live[i] += 1;
                        row.state = if silent { "Muted" } else { "Live EQ" }.into();
                    } else if ready && path == Path::Live && error.is_none() {
                        pending.push((i, report.rows[i].len(), silent));
                    } else {
                        row.state = error.unwrap_or_else(|| {
                            if !ready {
                                "Starting"
                            } else {
                                "Waiting for bus"
                            }
                            .into()
                        });
                    }
                }
            }
            report.rows[i].push(row);
        }
        self.active.retain(|pid, _| keep.contains(pid));
        // Decide after seeing every PID of an executable. A second PID that
        // failed to open must not leave the first playing a duplicate copy.
        let mut forward = HashSet::new();
        for (i, index, silent) in pending {
            let row = &mut report.rows[i][index];
            row.state = match report.decisions.route(&row.key) {
                Route::Direct => "Direct · check other sessions",
                Route::Hold => "Waiting for other sessions",
                Route::Bus if silent => "Muted",
                Route::Bus => {
                    forward.insert(row.pid);
                    report.live[i] += 1;
                    "Live EQ"
                }
            }
            .into();
        }
        forward.extend(&report.veil);
        for (pid, a) in &self.active {
            a.bridge.forward(forward.contains(pid));
        }
        report
    }
}
