//! Process-loopback captures a process and all its descendants, across every device.
//! Refuse an ambiguous tree instead of mixing its children twice or matching by volume.
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, PartialEq, Eq)]
pub struct Owner {
    pub pid: u32,
    pub key: String,
    pub endpoint: String,
    pub unique: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Path {
    Preview,
    Waiting,
    Live,
}

pub fn classify(
    pid: u32,
    sessions: &[Owner],
    parents: &HashMap<u32, u32>,
    mixer: u32,
    bus: &str,
) -> Result<Path, &'static str> {
    if pid == 0 || pid == mixer || !parents.contains_key(&pid) {
        return Err("Unverified process");
    }
    // A stale parent PID or cycle should never authorize a route.
    let includes = |mut child: u32| {
        for _ in 0..=parents.len() {
            if child == pid {
                return true;
            }
            let Some(parent) = parents.get(&child) else { return false };
            if *parent == 0 {
                return false;
            }
            child = *parent;
        }
        true
    };
    if !parents.contains_key(&mixer) || includes(mixer) {
        return Err("Would capture RustyMix");
    }
    let mut own = sessions.iter().filter(|s| s.pid == pid);
    let first = own.next().ok_or("No active app")?;
    if !first.unique || own.any(|s| !s.unique || s.key != first.key || s.endpoint != first.endpoint) {
        return Err("Multiple outputs or shared session");
    }
    if sessions.iter().any(|s| s.pid != pid && includes(s.pid)) {
        return Err("Child app also plays audio");
    }
    Ok(if bus.is_empty() {
        Path::Preview
    } else if first.endpoint == bus {
        Path::Live
    } else {
        Path::Waiting
    })
}

/// App routing preferences can be shared by several PIDs. One failed or
/// ambiguous owner keeps that whole executable off the shared bus.
#[derive(Default)]
pub struct Decisions(BTreeMap<String, bool>);
impl Decisions {
    pub fn report(&mut self, key: &str, ready: bool) {
        *self.0.entry(key.into()).or_insert(true) &= ready;
    }
    pub fn ready(&self, key: &str) -> bool {
        self.0.get(key).copied().unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn owner(pid: u32, endpoint: &str) -> Owner {
        Owner { pid, key: format!("{pid}.exe"), endpoint: endpoint.into(), unique: true }
    }
    #[test]
    fn unrelated_sessions_can_share_a_bus_and_a_pid_is_counted_once() {
        let parents = HashMap::from([(1, 0), (2, 0), (9, 0)]);
        let sessions = [owner(1, "bus"), owner(2, "bus"), owner(1, "bus")];
        for pid in [1, 2] {
            assert_eq!(classify(pid, &sessions, &parents, 9, "bus"), Ok(Path::Live));
            assert_eq!(classify(pid, &sessions, &parents, 9, ""), Ok(Path::Preview));
            assert_eq!(classify(pid, &sessions, &parents, 9, "other"), Ok(Path::Waiting));
        }
    }
    #[test]
    fn no_feedback_or_duplicate_process_trees() {
        let mut parents = HashMap::from([(1, 0), (2, 1), (3, 2), (9, 3)]);
        let s = [owner(1, "bus"), owner(3, "bus")];
        assert_eq!(classify(1, &s, &parents, 9, "bus"), Err("Would capture RustyMix"));
        parents.insert(9, 0);
        assert_eq!(classify(1, &s, &parents, 9, "bus"), Err("Child app also plays audio"));
        assert_eq!(classify(3, &s, &parents, 9, "bus"), Ok(Path::Live));
        assert!(classify(9, &s, &parents, 9, "bus").is_err());
        assert!(classify(3, &s, &HashMap::new(), 9, "bus").is_err());
    }
    #[test]
    fn shared_owners_and_multiple_outputs_fail_closed() {
        let parents = HashMap::from([(1, 0), (9, 0)]);
        let mut s = [owner(1, "bus"), owner(1, "speaker")];
        assert!(classify(1, &s, &parents, 9, "bus").is_err());
        s[1].endpoint = "bus".into();
        s[1].unique = false;
        assert!(classify(1, &s, &parents, 9, "bus").is_err());
        let mut d = Decisions::default();
        d.report("chat", false);
        d.report("chat", true);
        d.report("game", true);
        assert!(!d.ready("chat"));
        assert!(d.ready("game"));
        assert!(!d.ready("unknown"));
    }
}
