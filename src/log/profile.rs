//! Log profiles: a regex with named groups that splits each line into
//! columns. Includes the built-in profiles, migrations of old built-ins and
//! persistence (`profiles.json`).

use std::collections::HashSet;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config::{default_true, paths};

const FILE: &str = "profiles.json";

/// Profile describing how to split each log line into columns. The columns
/// come from the named groups (`?P<name>...`) of the regex.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogProfile {
    /// Stable identifier (it doesn't change when renaming or reordering):
    /// favorites and the session store this id, not the regex. 0 = unassigned
    /// (profiles from older versions; assigned on load).
    #[serde(default)]
    pub id: u64,
    pub name: String,
    pub pattern: String,
    /// Columns hidden in the grid with this profile (unless the file has its
    /// own choice, see `LogViewerApp::load_hidden_columns`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_columns: Vec<String>,
    /// Multiline records: lines that don't match the regex (e.g. an
    /// exception's stack trace) are joined to the previous row.
    #[serde(default = "default_true")]
    pub multiline: bool,
}

impl LogProfile {
    /// Multiline profile without an id or hidden columns.
    pub fn new(name: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            id: 0,
            name: name.into(),
            pattern: pattern.into(),
            hidden_columns: Vec::new(),
            multiline: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CompiledProfile {
    pub pattern: String,
    /// See `LogProfile::multiline`. The regex is compiled with `(?s)`: `.`
    /// spans the line breaks of the record.
    pub multiline: bool,
    pub regex: Regex,
    pub columns: Vec<String>,
}

impl CompiledProfile {
    /// Column with the date (for the date range filter).
    pub fn time_column(&self) -> Option<usize> {
        self.columns.iter().position(|c| {
            ["timestamp", "time", "ts", "date", "datetime"]
                .iter()
                .any(|n| c.eq_ignore_ascii_case(n))
        })
    }

    pub fn level_column(&self) -> Option<usize> {
        self.columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case("level"))
    }

    /// Column with the text of the message; if none has a known name, the
    /// last one (where the free text of a line usually is).
    pub fn message_column(&self) -> Option<usize> {
        ["msg", "message", "mensaje", "text", "request"]
            .iter()
            .find_map(|n| self.columns.iter().position(|c| c.eq_ignore_ascii_case(n)))
            .or_else(|| self.columns.len().checked_sub(1))
    }
}

pub fn compile_profile(p: &LogProfile) -> Result<CompiledProfile, regex::Error> {
    let regex = if p.multiline {
        Regex::new(&format!("(?s){}", p.pattern))?
    } else {
        Regex::new(&p.pattern)?
    };
    let mut columns: Vec<String> = regex
        .capture_names()
        .flatten()
        .map(|s| s.to_string())
        .collect();
    if columns.is_empty() {
        // No named groups: a single column with group 1 or the whole line.
        columns.push("value".to_string());
    }
    Ok(CompiledProfile {
        pattern: p.pattern.clone(),
        multiline: p.multiline,
        regex,
        columns,
    })
}

// ---------- built-in profiles ----------

/// Name of the generic built-in profile (the first one).
pub const GENERIC_NAME: &str = "Generic (timestamp level msg)";

/// Built-in profiles, with fixed ids 1..=N (by their position in the list).
pub fn builtin_profiles() -> Vec<LogProfile> {
    let mut list = builtin_list();
    for (i, p) in list.iter_mut().enumerate() {
        p.id = i as u64 + 1;
    }
    list
}

fn builtin_list() -> Vec<LogProfile> {
    vec![
        // The level goes in an optional group with `\b`: without it, `WARN`
        // won over `WARNING` and left "ING ..." in the message.
        LogProfile::new(
            GENERIC_NAME,
            r"^(?P<timestamp>\d{4}[-/]\d{2}[-/]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?)?\s*(?:(?P<level>DEBUG|INFO|WARNING|WARN|ERROR|TRACE|FATAL)\b)?\s*(?P<msg>.*)$",
        ),
        LogProfile::new(
            "log4j (%d [%t] LEVEL logger - msg)",
            r"^(?P<timestamp>\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[.,]\d+)\s+\[(?P<thread>[^\]]+)\]\s+(?P<level>DEBUG|INFO|WARN|ERROR|TRACE|FATAL)\s+(?P<logger>\S+)\s+-\s+(?P<msg>.*)$",
        ),
        // Optional referer and user agent: matches both Combined and Common.
        LogProfile::new(
            "Apache Combined",
            r#"^(?P<host>\S+) \S+ (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)(?: "(?P<referer>[^"]*)" "(?P<agent>[^"]*)")?$"#,
        ),
        LogProfile::new(
            "Syslog",
            r"^(?P<timestamp>\w{3}\s+\d{1,2} \d{2}:\d{2}:\d{2})\s+(?P<host>\S+)\s+(?P<process>[^:]+):\s*(?P<msg>.*)$",
        ),
        LogProfile::new(
            "Spring Boot",
            r"^(?P<timestamp>\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}[.,]\d+)\s+(?P<level>TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL)\s+(?P<pid>\d+)\s+---\s+\[(?P<thread>[^\]]+)\]\s+(?P<logger>\S+)\s*:\s*(?P<msg>.*)$",
        ),
        LogProfile::new(
            "Python logging",
            r"^(?P<timestamp>\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}[.,]\d+)\s+-\s+(?P<logger>\S+)\s+-\s+(?P<level>DEBUG|INFO|WARNING|WARN|ERROR|CRITICAL)\s+-\s+(?P<msg>.*)$",
        ),
        LogProfile::new(
            "Serilog (.NET)",
            r"^\[(?P<timestamp>[^\]]+?)\s+(?P<level>VRB|DBG|INF|INFO|WRN|WARNING|ERR|ERROR|FTL|FATAL)\]\s*(?P<msg>.*)$",
        ),
        LogProfile::new(
            "Nginx Access",
            r#"^(?P<host>\S+) - (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)(?: "(?P<referer>[^"]*)" "(?P<agent>[^"]*)")?$"#,
        ),
        LogProfile::new(
            "Syslog (RFC5424)",
            r"^<(?P<priority>\d+)>(?P<version>\d+)\s+(?P<timestamp>\S+)\s+(?P<host>\S+)\s+(?P<app>\S+)\s+(?P<proc>\S+)\s+(?P<msgid>\S+)\s+(?P<structured>\[.*?\]|-)\s*(?P<msg>.*)$",
        ),
        LogProfile::new(
            "JSON Pino (level, time, msg)",
            r#"^\s*\{\s*"level"\s*:\s*(?P<level>[^,}]+)\s*,\s*"time"\s*:\s*(?P<timestamp>[^,}]+).*?"msg"\s*:\s*"(?P<msg>(?:[^"\\]|\\.)*)".*\}\s*$"#,
        ),
        LogProfile::new(
            "logfmt / Loki (ts, level, msg)",
            r#"^(?:ts=(?P<timestamp>\S+)\s+)?level=(?P<level>[A-Za-z]+)\s+msg="(?P<msg>(?:[^"\\]|\\.)*)"(?:\s+(?P<extra>.*))?$"#,
        ),
        // `##| date ~~ session ~~ ip ~~ … ~~ level ~~ message ~~ extra |##`.
        // Everything after the level goes to `msg` (also the extra part, e.g.
        // an exception and its stack trace). The closing `|##` is optional: in
        // multiline entries the first line doesn't have it.
        LogProfile::new(
            "Logs UDA",
            r#"^##\|\s*(?P<timestamp>\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2}[:.,]\d+)\s*~~\s*(?P<session>[^\s~]*)\s*~~\s*(?P<ip>[^\s~]*)\s*~~\s*(?P<user>[^\s~]*)\s*~~\s*(?P<profile>[^\s~]*)\s*~~\s*(?P<app>[^\s~]*)\s*~~\s*(?P<server>[^\s~]*)\s*~~\s*(?P<subsystem>[^~]*?)\s*~~\s*(?P<thread>[^\s~]*)\s*~~\s*(?P<logger>\S+)\s+~~\s+(?P<level>DEBUG|INFO|WARN|ERROR|TRACE|FATAL)\s+~~\s+(?P<msg>.*?)(?:\s*~~)?\s*(?:\|##)?$"#,
        ),
        LogProfile::new(
            "Kubernetes CRI (stdout/stderr)",
            r"^(?P<timestamp>\S+)\s+(?P<stream>stdout|stderr)\s+(?P<flag>[FP])\s+(?P<msg>.*)$",
        ),
    ]
}

// ---------- migrations of old built-ins ----------

/// Names of built-in profiles in older versions: `(old name, current name)`.
/// Built-ins are matched by name in profiles.json and settings.json.
const LEGACY_BUILTIN_NAMES: &[(&str, &str)] = &[("Genérico (timestamp level msg)", GENERIC_NAME)];

/// If `name` is the old name of a built-in profile, returns the current one.
pub fn upgrade_legacy_name(name: &str) -> Option<&'static str> {
    LEGACY_BUILTIN_NAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map(|(_, new)| *new)
}

/// Buggy patterns published by older versions of the built-ins:
/// `(built-in name, old pattern)`. They were stored literally in
/// profiles.json and in each favorite, so they are upgraded on load.
pub const LEGACY_BUILTIN_PATTERNS: &[(&str, &str)] = &[
    (
        GENERIC_NAME,
        r"^(?P<timestamp>\d{4}[-/]\d{2}[-/]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?)?\s*(?P<level>DEBUG|INFO|WARN|WARNING|ERROR|TRACE|FATAL)?\s*(?P<msg>.*)$",
    ),
    (
        "Apache Combined",
        r#"^(?P<host>\S+) \S+ (?P<user>\S+) \[(?P<timestamp>[^\]]+)\] "(?P<request>[^"]*)" (?P<status>\d{3}) (?P<size>\S+)$"#,
    ),
    (
        "Logs UDA",
        r#"^##\|\s*(?P<timestamp>\d{4}/\d{2}/\d{2} \d{2}:\d{2}:\d{2}[:.,]\d+)\s*~~\s*(?P<session>[^\s~]*)\s*~~\s*(?P<ip>[^\s~]*)\s*~~\s*(?P<user>[^\s~]*)\s*~~\s*(?P<profile>[^\s~]*)\s*~~\s*(?P<app>[^\s~]*)\s*~~\s*(?P<server>[^\s~]*)\s*~~\s*(?P<subsystem>[^~]*?)\s*~~\s*(?P<thread>[^\s~]*)\s*~~\s*(?P<logger>\S+)\s+~~\s+(?P<level>DEBUG|INFO|WARN|ERROR|TRACE|FATAL)\s+~~\s+(?P<msg>.*?)(?:\s+~~\s*(?P<extra>.*?)\s*\|##)?$"#,
    ),
];

/// If `pattern` is an old built-in pattern, returns the current one. User
/// patterns (any other text) are left alone.
pub fn upgrade_legacy_pattern(pattern: &str) -> Option<String> {
    let (name, _) = LEGACY_BUILTIN_PATTERNS
        .iter()
        .find(|(_, old)| *old == pattern)?;
    builtin_profiles()
        .into_iter()
        .find(|p| p.name == *name)
        .map(|p| p.pattern)
}

/// Merges the missing built-ins (by name) into the stored profiles and
/// upgrades old built-in names and patterns (see `upgrade_legacy_name` and
/// `upgrade_legacy_pattern`). This way future versions can add profiles
/// without overwriting the user's. Built-ins deleted by the user (`deleted`,
/// by name) are not added back. Returns `(profiles, changed)`. Pure function.
pub fn merge_profiles(stored: Vec<LogProfile>, deleted: &[String]) -> (Vec<LogProfile>, bool) {
    let mut out = stored;
    let mut changed = false;
    for i in 0..out.len() {
        if let Some(new) = upgrade_legacy_name(&out[i].name)
            && !out.iter().any(|p| p.name == new)
        {
            out[i].name = new.to_string();
            changed = true;
        }
    }
    for p in out.iter_mut() {
        if let Some(pattern) = upgrade_legacy_pattern(&p.pattern) {
            p.pattern = pattern;
            changed = true;
        }
    }
    for mut builtin in builtin_profiles() {
        if !out.iter().any(|p| p.name == builtin.name) && !deleted.contains(&builtin.name) {
            // Its fixed id may already be taken by a user profile.
            if out.iter().any(|p| p.id == builtin.id) {
                builtin.id = 0;
            }
            out.push(builtin);
            changed = true;
        }
    }
    if out.is_empty() {
        out = builtin_profiles();
        changed = true;
    }
    changed |= assign_profile_ids(&mut out);
    (out, changed)
}

/// Gives a free id to profiles without one (0) or with a repeated one.
/// Returns whether any changed.
pub fn assign_profile_ids(profiles: &mut [LogProfile]) -> bool {
    let mut used = HashSet::new();
    let mut next = profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1;
    let mut changed = false;
    for p in profiles.iter_mut() {
        if p.id == 0 || !used.insert(p.id) {
            p.id = next;
            used.insert(next);
            next += 1;
            changed = true;
        }
    }
    changed
}

/// Id for a new profile.
pub fn next_profile_id(profiles: &[LogProfile]) -> u64 {
    profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1
}

// ---------- persistence (profiles.json) ----------

/// Loads the profiles from the config file. If it doesn't exist, it is
/// created with the built-ins. If it exists but lacks new built-ins, they are
/// added.
pub fn load_profiles(deleted: &[String]) -> Vec<LogProfile> {
    let Some(path) = paths::config_file(FILE) else {
        return builtin_profiles();
    };
    let stored: Vec<LogProfile> = paths::load_json(FILE).unwrap_or_else(builtin_profiles);
    let (merged, changed) = merge_profiles(stored, deleted);
    if changed || !path.is_file() {
        save_profiles(&merged);
    }
    merged
}

pub fn save_profiles(profiles: &[LogProfile]) {
    paths::save_json(FILE, profiles);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtins_compile_with_columns() {
        let profiles = builtin_profiles();
        assert!(profiles.len() >= 10, "at least 10 profiles expected");
        for p in &profiles {
            let c = compile_profile(p)
                .unwrap_or_else(|e| panic!("profile '{}' doesn't compile: {e}", p.name));
            assert!(
                !c.columns.is_empty(),
                "profile '{}' without columns",
                p.name
            );
        }
    }

    #[test]
    fn merge_adds_missing_builtins_without_clobbering_user_ones() {
        let stored = vec![LogProfile::new("Mine", r"^(?P<msg>.*)$")];
        let (merged, changed) = merge_profiles(stored, &[]);
        assert!(changed);
        assert_eq!(merged[0].name, "Mine");
        assert_eq!(merged[0].pattern, r"^(?P<msg>.*)$");
        // Every built-in present exactly once.
        for b in builtin_profiles() {
            assert_eq!(merged.iter().filter(|p| p.name == b.name).count(), 1);
        }
        // No changes when it's already complete.
        let (merged2, changed2) = merge_profiles(merged.clone(), &[]);
        assert!(!changed2);
        assert_eq!(merged2.len(), merged.len());
    }

    #[test]
    fn merge_upgrades_legacy_builtin_patterns() {
        let (generic_name, old_generic) = LEGACY_BUILTIN_PATTERNS[0];
        let (_, old_apache) = LEGACY_BUILTIN_PATTERNS[1];
        let custom = r"^(?P<msg>.*)$";
        let stored = vec![
            LogProfile::new(generic_name, old_generic),
            // A user profile with a copy of the old pattern is fixed too.
            LogProfile::new("My Apache", old_apache),
            LogProfile::new("Mine", custom),
        ];
        let (merged, changed) = merge_profiles(stored, &[]);
        assert!(changed);
        let builtins = builtin_profiles();
        let current = |name: &str| {
            builtins
                .iter()
                .find(|p| p.name == name)
                .map(|p| p.pattern.clone())
                .unwrap()
        };
        assert_eq!(merged[0].pattern, current(generic_name));
        assert_eq!(merged[1].name, "My Apache");
        assert_eq!(merged[1].pattern, current("Apache Combined"));
        assert_eq!(merged[2].pattern, custom);
        for (_, old) in LEGACY_BUILTIN_PATTERNS {
            assert!(merged.iter().all(|p| p.pattern != *old));
        }
        // A second pass changes nothing.
        let (_, changed2) = merge_profiles(merged, &[]);
        assert!(!changed2);
    }

    #[test]
    fn merge_renames_legacy_builtin_names_without_duplicating_them() {
        let (old_name, new_name) = LEGACY_BUILTIN_NAMES[0];
        let mut old = builtin_profiles().remove(0);
        old.name = old_name.to_string();
        old.hidden_columns = vec!["timestamp".to_string()];
        let (merged, changed) = merge_profiles(vec![old], &[]);
        assert!(changed);
        assert_eq!(merged[0].name, new_name);
        assert_eq!(merged[0].hidden_columns, ["timestamp"]);
        assert_eq!(merged.iter().filter(|p| p.name == new_name).count(), 1);
        assert!(merged.iter().all(|p| p.name != old_name));
        assert_eq!(upgrade_legacy_name(old_name), Some(new_name));
        assert_eq!(upgrade_legacy_name("Syslog"), None);
    }

    #[test]
    fn merge_does_not_readd_deleted_builtins() {
        let deleted = vec!["Syslog".to_string()];
        let (merged, _) = merge_profiles(vec![], &deleted);
        assert!(merged.iter().all(|p| p.name != "Syslog"));
        assert_eq!(merged.len(), builtin_profiles().len() - 1);
    }

    #[test]
    fn merge_empty_seeds_builtins() {
        let (merged, changed) = merge_profiles(vec![], &[]);
        assert!(changed);
        assert_eq!(merged.len(), builtin_profiles().len());
    }

    #[test]
    fn builtin_samples_match_expected_groups() {
        // (profile, sample line, [(group, expected value)])
        type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);
        let cases: &[Case] = &[
            (
                "Logs UDA",
                "##| 2026/09/28 10:15:02:117 ~~ 99812 ~~ 10.0.0.7 ~~ USR01 ~~ PERF1 ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ 12 ~~ com.example.Service ~~ WARN ~~ Slow response time ~~  |##",
                &[
                    ("timestamp", "2026/09/28 10:15:02:117"),
                    ("session", "99812"),
                    ("user", "USR01"),
                    ("subsystem", "Trace Subsystem"),
                    ("logger", "com.example.Service"),
                    ("level", "WARN"),
                    ("msg", "Slow response time"),
                ],
            ),
            (
                // First line of a multiline entry: no closing part.
                "Logs UDA",
                "##| 2026/09/28 10:15:03:001 ~~  ~~  ~~  ~~  ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ 0 ~~ com.example.Dao ~~ DEBUG ~~ SELECT *",
                &[("level", "DEBUG"), ("msg", "SELECT *")],
            ),
            (
                GENERIC_NAME,
                "2026-09-26 10:00:01 WARNING disk almost full",
                &[
                    ("timestamp", "2026-09-26 10:00:01"),
                    ("level", "WARNING"),
                    ("msg", "disk almost full"),
                ],
            ),
            (
                GENERIC_NAME,
                "2026-09-26 10:00:01,5 ERROR: boom",
                &[
                    ("timestamp", "2026-09-26 10:00:01,5"),
                    ("level", "ERROR"),
                    ("msg", ": boom"),
                ],
            ),
            (
                // A word starting with a level is not a level.
                GENERIC_NAME,
                "INFORMATION from the system",
                &[
                    ("level", "<missing>"),
                    ("msg", "INFORMATION from the system"),
                ],
            ),
            (
                "Apache Combined",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326 "http://e.com/" "Mozilla/4.08""#,
                &[
                    ("host", "127.0.0.1"),
                    ("user", "frank"),
                    ("status", "200"),
                    ("size", "2326"),
                    ("referer", "http://e.com/"),
                    ("agent", "Mozilla/4.08"),
                ],
            ),
            (
                // Common format (no referer or agent): it matches too.
                "Apache Combined",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326"#,
                &[("size", "2326"), ("referer", "<missing>")],
            ),
            (
                "Nginx Access",
                r#"127.0.0.1 - frank [10/Oct/2000:13:55:36 -0700] "GET /a.gif HTTP/1.0" 200 2326 "http://e.com/" "Mozilla""#,
                &[
                    ("host", "127.0.0.1"),
                    ("user", "frank"),
                    ("request", "GET /a.gif HTTP/1.0"),
                    ("status", "200"),
                    ("agent", "Mozilla"),
                ],
            ),
            (
                "Spring Boot",
                "2026-09-26 10:00:01.123  INFO 12345 --- [            main] com.example.MyApp                          : Started application",
                &[
                    ("timestamp", "2026-09-26 10:00:01.123"),
                    ("level", "INFO"),
                    ("pid", "12345"),
                    ("logger", "com.example.MyApp"),
                    ("msg", "Started application"),
                ],
            ),
            (
                "Python logging",
                "2026-09-26 10:00:01,123 - myapp.module - INFO - Server started on port 8080",
                &[
                    ("timestamp", "2026-09-26 10:00:01,123"),
                    ("logger", "myapp.module"),
                    ("level", "INFO"),
                    ("msg", "Server started on port 8080"),
                ],
            ),
            (
                "Serilog (.NET)",
                "[10:00:01 INF] Server listening on port 8080",
                &[
                    ("timestamp", "10:00:01"),
                    ("level", "INF"),
                    ("msg", "Server listening on port 8080"),
                ],
            ),
            (
                "Syslog (RFC5424)",
                r#"<165>1 2026-09-26T10:00:01.123Z myhost myapp 1234 ID47 [exampleSDID@32473 iut="3"] Application started"#,
                &[
                    ("priority", "165"),
                    ("host", "myhost"),
                    ("app", "myapp"),
                    ("msg", "Application started"),
                ],
            ),
            (
                "JSON Pino (level, time, msg)",
                r#"{"level":30,"time":1729946401123,"pid":1234,"hostname":"web-1","msg":"request completed"}"#,
                &[
                    ("level", "30"),
                    ("timestamp", "1729946401123"),
                    ("msg", "request completed"),
                ],
            ),
            (
                "logfmt / Loki (ts, level, msg)",
                r#"ts=2026-09-26T10:00:01Z level=info msg="request completed" method=GET path=/"#,
                &[
                    ("timestamp", "2026-09-26T10:00:01Z"),
                    ("level", "info"),
                    ("msg", "request completed"),
                    ("extra", "method=GET path=/"),
                ],
            ),
            (
                "Kubernetes CRI (stdout/stderr)",
                "2026-09-26T10:00:01.123456789Z stdout F some log line here",
                &[
                    ("timestamp", "2026-09-26T10:00:01.123456789Z"),
                    ("stream", "stdout"),
                    ("flag", "F"),
                    ("msg", "some log line here"),
                ],
            ),
        ];
        let profiles = builtin_profiles();
        for (name, line, expects) in cases {
            let p = profiles
                .iter()
                .find(|p| p.name == *name)
                .unwrap_or_else(|| panic!("profile '{name}' is missing"));
            let c = compile_profile(p).unwrap();
            let caps = c
                .regex
                .captures(line)
                .unwrap_or_else(|| panic!("profile '{name}' doesn't match the sample"));
            for (group, want) in *expects {
                let got = caps.name(group).map(|m| m.as_str()).unwrap_or("<missing>");
                assert_eq!(got, *want, "profile '{name}' group '{group}'");
            }
        }
    }

    #[test]
    fn profiles_get_stable_unique_ids() {
        let builtins = builtin_profiles();
        let ids: Vec<u64> = builtins.iter().map(|p| p.id).collect();
        assert_eq!(ids, (1..=builtins.len() as u64).collect::<Vec<_>>());
        // Stored by a version without ids: each one gets a free id, without
        // overwriting the ones they already had.
        let stored = vec![
            LogProfile {
                id: 0,
                ..builtins[0].clone()
            },
            LogProfile::new("Mine", r"^(?P<msg>.*)$"),
        ];
        let (merged, changed) = merge_profiles(stored, &[]);
        assert!(changed);
        let mut all: Vec<u64> = merged.iter().map(|p| p.id).collect();
        assert!(all.iter().all(|&id| id > 0));
        all.sort();
        all.dedup();
        assert_eq!(all.len(), merged.len(), "repeated ids");
        // Stable: another pass doesn't change them.
        let (again, changed2) = merge_profiles(merged.clone(), &[]);
        assert!(!changed2);
        assert_eq!(
            again.iter().map(|p| p.id).collect::<Vec<_>>(),
            merged.iter().map(|p| p.id).collect::<Vec<_>>()
        );
    }
}
