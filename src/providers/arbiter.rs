use std::env;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::model::{ArbiterState, Reading};

const ENV: &str = "ARBITER_STATE_FILE";
/// Where the daemon writes, most likely first; the first that exists wins.
const HOME_PATHS: [&str; 2] = [
    ".config/compose/data/arbiter/state.json",
    ".local/state/e-arbiter/state.json",
];
const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Head {
    version: u32,
}

/// The arbiter's state file, re-read only when its mtime (or its path) changes.
#[derive(Default)]
pub struct ArbiterDriver {
    seen: Option<(PathBuf, Option<SystemTime>)>,
}

impl ArbiterDriver {
    fn common_path() -> PathBuf {
        env::var_os(ENV).map_or_else(
            || {
                let home = env::home_dir().unwrap_or_default();
                let all = HOME_PATHS.map(|p| home.join(p));
                all.iter().find(|p| p.exists()).unwrap_or(&all[0]).clone()
            },
            PathBuf::from,
        )
    }

    fn run_read(path: PathBuf, mtime: Option<SystemTime>) -> Reading {
        let Some(mtime) = mtime else {
            return Reading::Missing(path);
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text, mtime.duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())),
            Err(e) => Reading::Broken(format!("{}: {e}", path.display())),
        }
    }

    // ############################################################

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A reading when the file appeared, changed or vanished since the last call, else `None`: a stat per tick.
    pub fn run(&mut self) -> Option<Reading> {
        let path = Self::common_path();
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let key = (path.clone(), mtime);
        (self.seen.as_ref() != Some(&key)).then(|| {
            self.seen = Some(key);
            Self::run_read(path, mtime)
        })
    }

    /// The version is read first and alone: a future schema may not fit this one, and must say so, not fail.
    #[must_use]
    pub fn parse(text: &str, seen: f64) -> Reading {
        match serde_json::from_str::<Head>(text) {
            Err(e) => Reading::Broken(format!("state.json: {e}")),
            Ok(Head { version }) if version != VERSION => Reading::Broken(format!(
                "state.json version {version}: this procs reads version {VERSION}"
            )),
            Ok(_) => serde_json::from_str::<ArbiterState>(text).map_or_else(
                |e| Reading::Broken(format!("state.json: {e}")),
                |mut state| {
                    // ### The table's order is the state's: the selection indexes it.
                    state.tenants.sort_by(|a, b| {
                        (a.kind.rank(), std::cmp::Reverse(a.measured), &a.name).cmp(&(
                            b.kind.rank(),
                            std::cmp::Reverse(b.measured),
                            &b.name,
                        ))
                    });
                    Reading::Live {
                        state: Box::new(state),
                        seen,
                    }
                },
            ),
        }
    }
}

// ##### TESTS #####

#[cfg(test)]
mod tests {
    use super::ArbiterDriver;
    use crate::model::{Phase, Reading, StepKind, TenantKind};

    const FIXTURE: &str = include_str!("../../tests/fixtures/arbiter_state.json");

    fn live(text: &str) -> crate::model::ArbiterState {
        match ArbiterDriver::parse(text, 7.0) {
            Reading::Live { state, seen } => {
                assert!((seen - 7.0).abs() < f64::EPSILON);
                *state
            }
            other => panic!("expected a live reading, got {other:?}"),
        }
    }

    /// A real state.json written by e-arbiter 0.1.3: the daemon's own output is the contract.
    const LIVE: &str = include_str!("../../tests/fixtures/arbiter_state_live.json");

    #[test]
    fn test_parse_live_daemon_output() {
        let s = live(LIVE);
        assert!(!s.tenants.is_empty());
        assert!(s.plan.iter().all(|p| p.at.is_none()));
        assert!(s.recent.iter().all(|r| r.at.is_some()));
    }

    #[test]
    fn test_parse_fixture_reads_every_section_and_ignores_unknown_fields() {
        let s = live(FIXTURE);
        assert!(s.lead);
        assert_eq!(s.devices.len(), 2);
        assert_eq!(s.devices[0].total, 25_757_220_864);
        assert_eq!(s.tenants.len(), 4);
        assert_eq!(s.tenants[0].kind, TenantKind::Elastic);
        assert_eq!(s.tenants[0].yields.as_deref(), Some("kvcached"));
        assert_eq!(s.tenants[2].phase, Phase::Asleep);
        assert_eq!(s.tenants[3].needs, ["whisper", "comfy"]);
        assert_eq!(s.plan[0].kind, StepKind::SetLimit);
        assert_eq!(s.recent.len(), 2);
    }

    #[test]
    fn test_parse_orders_tenants_by_kind_then_measured_then_name() {
        let s = live(
            r#"{"version":1,"tenants":[
            {"name":"b","kind":"resident","measured":5},{"name":"a","kind":"resident","measured":5},
            {"name":"big","kind":"resident","measured":9},{"name":"x","kind":"exclusive"},
            {"name":"u","kind":"zzz"},{"name":"bu","kind":"burst"},{"name":"el","kind":"elastic"}]}"#,
        );
        let names: Vec<&str> = s.tenants.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["el", "bu", "big", "a", "b", "x", "u"]);
    }

    #[test]
    fn test_parse_null_kv_limit_and_expires_at() {
        let s = live(FIXTURE);
        assert_eq!(s.tenants[0].kv_limit, Some(2_040_109_465));
        assert_eq!(s.tenants[0].expires_at, None);
        assert_eq!(s.tenants[2].kv_limit, None);
        assert_eq!(s.tenants[1].expires_at, Some(1_764_681_310.0));
    }

    #[test]
    fn test_parse_unknown_enum_words_degrade_never_fail() {
        let s = live(
            r#"{"version":1,"tenants":[{"name":"x","kind":"quantum","phase":"dreaming"}],"plan":[{"kind":"teleport"}]}"#,
        );
        assert_eq!(s.tenants[0].kind, TenantKind::Unknown);
        assert_eq!(s.tenants[0].phase, Phase::Unknown);
        assert_eq!(s.plan[0].kind, StepKind::Unknown);
    }

    #[test]
    fn test_parse_unknown_version_says_so_without_reading_the_rest() {
        let Reading::Broken(msg) = ArbiterDriver::parse(r#"{"version":2,"devices":"a new shape"}"#, 0.0) else {
            panic!("version 2 must not parse");
        };
        assert!(msg.contains("version 2"), "{msg}");
    }

    #[test]
    fn test_parse_garbage_and_missing_version_are_broken() {
        assert!(matches!(ArbiterDriver::parse("not json", 0.0), Reading::Broken(_)));
        assert!(matches!(ArbiterDriver::parse("{}", 0.0), Reading::Broken(_)));
    }
}
