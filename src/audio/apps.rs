//! Per-app loopback is opt-in. In preview we only measure the processed
//! packets. In live mode keep the renderer silent until Windows actually
//! shows the app playing on the chosen bus, even if routing reported success.
use super::{Session, bridge::Bridge, loopback, program_name};
use crate::{
    model::{Balance, Config},
    streams::{Decisions, Owner, Path, Route, classify},
    studio::{MIC, Patch},
};
use std::collections::{HashMap, HashSet};
use windows::Win32::Media::Audio::AudioSessionStateActive;

#[derive(Default)]
pub struct Apps {
    active: HashMap<u32, (String, usize, Bridge)>,
    parents: HashMap<u32, u32>,
}
#[derive(Default)]
pub struct Report {
    pub decisions: Decisions,
    pub rows: [Vec<crate::shared::StreamRow>; MIC],
    pub live: [usize; MIC],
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
            if s.pid == 0 || unsafe { s.control.GetState() }.ok() != Some(AudioSessionStateActive) {
                continue;
            }
            if !unsafe { s.volume.GetMute() }.is_ok_and(|v| !v.as_bool()) {
                muted.insert(s.pid);
            }
            owners.push(Owner { pid: s.pid, key: s.key.clone(), endpoint: s.endpoint.clone(), unique: s.unique });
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
                    if self.active.get(&pid).is_some_and(|(old, j, b)| old != key || *j != i || b.patch != *patch) {
                        self.active.remove(&pid);
                    }
                    let (_, _, bridge) = self.active.entry(pid).or_insert_with(|| {
                        (key.clone(), i, Bridge::for_app(i, patch.clone(), &config.studio.strips[i], pid))
                    });
                    let silent = muted.contains(&pid) || config.session_level(key, balance) <= 0.;
                    let (ready, peak, error) = bridge.app_update(&config.studio.strips[i]);
                    let route = if error.is_some() || path == Path::Preview {
                        Route::Direct
                    } else if ready {
                        Route::Bus
                    } else {
                        Route::Hold
                    };
                    report.decisions.report(key, route);
                    row.peak = peak;
                    if ready && path == Path::Live && error.is_none() {
                        pending.push((i, report.rows[i].len(), silent));
                    } else {
                        row.state = error.unwrap_or_else(|| {
                            if !ready {
                                "Starting"
                            } else if path == Path::Preview {
                                "Meter only"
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
        for (pid, (_, _, worker)) in &self.active {
            worker.forward(forward.contains(pid));
        }
        report
    }
}
