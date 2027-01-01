//! Shared agent state. Collectors mutate it through [`Hub::update`]; the server
//! serializes snapshots and gets notified of changes through a watch channel.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::gaze::GazeState;
use crate::power::PowerState;
use crate::stream::{Quality, StreamStats};

#[derive(Debug, Default, Serialize)]
pub struct State {
    pub agent: AgentInfo,
    pub steam: SteamState,
    pub power: Option<PowerState>,
    pub steamos: SteamOsState,
    /// Present while the headset-view stream runs (i.e. someone is watching).
    pub stream: Option<StreamStats>,
    /// The mirror's quality setting (see stream.rs).
    pub stream_quality: Quality,
    /// The mirror's gaze highlight (see gaze.rs).
    pub gaze: GazeState,
}

/// The newest SteamOS this agent has been tried on; bump it when a newer one works. The agent
/// relies on undocumented Steam and SteamVR internals, so on a newer release (`is_untested`)
/// the app and `check` say so instead of leaving a broken feature unexplained.
pub const TESTED_STEAMOS: &str = "0.5.12";

/// True if SteamOS `version` is a newer release (major.minor) than `tested`. Patch releases
/// come too often to count, and a version that doesn't parse isn't judged.
pub fn is_untested(version: &str, tested: &str) -> bool {
    let release = |v: &str| {
        let mut parts = v.split('.').map(|part| part.parse::<u32>().ok());
        Some((parts.next()??, parts.next()??))
    };
    matches!((release(version), release(tested)), (Some(running), Some(tested)) if running > tested)
}

#[derive(Debug, Default, Serialize)]
pub struct AgentInfo {
    pub version: &'static str,
    pub tested_steamos: &'static str,
    pub hostname: String,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
}

/// Reported by `shim.js`. Topics stay loose JSON: the Steam APIs behind them change often.
#[derive(Debug, Default, Serialize)]
pub struct SteamState {
    pub connected: bool,
    pub error: Option<String>,
    pub last_event_ms: Option<u64>,
    pub topics: BTreeMap<String, Value>,
    /// Per-topic errors reported by the shim; cleared when the topic reports again.
    pub topic_errors: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize)]
pub struct SteamOsState {
    pub available: bool,
    pub error: Option<String>,
    pub properties: BTreeMap<String, Value>,
}

pub struct Hub {
    state: RwLock<State>,
    version: watch::Sender<u64>,
}

impl Hub {
    pub fn new(hostname: String) -> Arc<Self> {
        let now = now_ms();
        let state = State {
            agent: AgentInfo {
                version: env!("CARGO_PKG_VERSION"),
                tested_steamos: TESTED_STEAMOS,
                hostname,
                started_at_ms: now,
                updated_at_ms: now,
            },
            ..Default::default()
        };
        Arc::new(Self {
            state: RwLock::new(state),
            version: watch::Sender::new(0),
        })
    }

    pub fn update(&self, f: impl FnOnce(&mut State)) {
        {
            let mut state = self.state.write().unwrap();
            f(&mut state);
            state.agent.updated_at_ms = now_ms();
        }
        self.version.send_modify(|v| *v += 1);
    }

    /// For values reported far more often than they change: only a change notifies the app.
    pub fn update_if_changed<T: PartialEq>(&self, field: impl FnOnce(&mut State) -> &mut T, value: T) {
        {
            let mut state = self.state.write().unwrap();
            let slot = field(&mut state);
            if *slot == value {
                return;
            }
            *slot = value;
            state.agent.updated_at_ms = now_ms();
        }
        self.version.send_modify(|v| *v += 1);
    }

    pub fn snapshot_json(&self) -> String {
        serde_json::to_string(&*self.state.read().unwrap()).expect("state serializes")
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.version.subscribe()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_release_is_untested() {
        assert!(is_untested("0.6.0", "0.5.12"));
        assert!(is_untested("1.0", "0.5.12"));
        assert!(!is_untested("0.5.12", "0.5.12"));
        assert!(!is_untested("0.5.13", "0.5.12"), "patch releases don't count");
        assert!(!is_untested("0.4.3", "0.5.12"));
        assert!(!is_untested("0.10.0", "0.10.1"));
        assert!(is_untested("0.10.0", "0.9.5"), "compared as numbers");
        assert!(!is_untested("", "0.5.12"));
        assert!(!is_untested("rolling", "0.5.12"));
    }
}
