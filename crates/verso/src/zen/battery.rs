//! The battery's history: `battery.jsonl`, a line every half hour and at
//! sleep, wake and charging changes, and what it says about drain.
use crate::platform::Battery;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const EVERY: u64 = 30 * 60;
const KEPT: usize = 6000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reading {
    pub at: u64,
    pub percent: u8,
    pub charging: bool,
    /// What the Kindle does from here on.
    pub awake: bool,
}
static LAST: Mutex<Option<Reading>> = Mutex::new(None);

fn file(store: &Store) -> PathBuf {
    store.root().join("battery.jsonl")
}
/// Keeps `battery` if it's time for a line or something changed.
pub fn note(store: &Store, battery: Battery, awake: bool) {
    if cfg!(test) {
        return;
    }
    let now = Reading { at: crate::update::unix_now(), percent: battery.percent, charging: battery.charging, awake };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let same = last.is_some_and(|l| (l.charging, l.awake) == (now.charging, now.awake) && now.at < l.at + EVERY);
    if same {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    let path = file(store);
    if first {
        let old = load(store);
        if old.len() > KEPT {
            let lines: String = old[old.len() - KEPT / 2..].iter().map(line).collect();
            let _ = crate::store::atomic_bytes(&path, lines.as_bytes());
        }
    }
    let file = std::fs::File::options().create(true).append(true).open(path);
    if let Err(e) = file.and_then(|mut f| f.write_all(line(&now).as_bytes())) {
        log::warn!("battery history: {e}");
    }
}
fn line(r: &Reading) -> String {
    serde_json::to_string(r).expect("plain data") + "\n"
}
pub fn load(store: &Store) -> Vec<Reading> {
    let text = std::fs::read_to_string(file(store)).unwrap_or_default();
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
pub fn clear(store: &Store) {
    let _ = std::fs::remove_file(file(store));
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Percent an hour, awake and asleep, over `readings`; None without an hour.
/// Gaps the app was closed for and time on the charger don't count.
pub fn drain(readings: &[Reading]) -> (Option<f32>, Option<f32>) {
    let (mut lost, mut secs) = ([0u32; 2], [0u64; 2]);
    for pair in readings.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span = b.at.saturating_sub(a.at);
        if a.charging || b.percent > a.percent || (a.awake && span > 2 * EVERY) {
            continue;
        }
        lost[usize::from(a.awake)] += u32::from(a.percent - b.percent);
        secs[usize::from(a.awake)] += span;
    }
    let rate = |i: usize| (secs[i] >= 3600).then(|| lost[i] as f32 * 3600.0 / secs[i] as f32);
    (rate(1), rate(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drain_leaves_out_charging() {
        let r = |h: u64, percent, charging, awake| Reading { at: h * 1800, percent, charging, awake };
        let all = [r(0, 80, false, true), r(1, 78, false, true), r(2, 76, false, false), r(12, 71, true, true), r(13, 90, false, true)];
        let (awake, asleep) = drain(&all);
        assert_eq!((awake, asleep), (Some(4.0), Some(1.0)));
    }
}
