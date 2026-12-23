//! Column detector: from the lines of a log it proposes a regex that splits
//! them into columns. Self-contained module: only used by the "Detect"
//! button of the profiles modal (see `ProfileManager::detect`).
//!
//! Steps:
//! 1. If an existing profile matches almost every line and fills most of its
//!    columns, that one is proposed.
//! 2. Otherwise continuation lines (multiline entries) are discarded, a
//!    fixed prefix/suffix is looked for (e.g. `##|` … `|##`) along with a
//!    delimiter appearing the same number of times in almost every line
//!    (`~~`, tab, `|`, `;`…). Each column is classified by its content
//!    (date, level, IP, number, logger, text) and the regex is generated.
//! 3. No delimiter: look for a date at the start, fields in brackets and the
//!    level word; the rest of the line is the message.
//!
//! The result is always a proposal: the user reviews it in the modal.

use std::collections::HashMap;

use regex::Regex;

use super::profile::{LogProfile, compile_profile};

/// Maximum lines analyzed.
const SAMPLE: usize = 500;
/// Minimum fraction of lines that must follow a rule to accept it.
const MIN_SHARE: f32 = 0.85;

/// Detector proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub pattern: String,
    pub columns: Vec<String>,
    /// Existing profile chosen (step 1), if that's the case.
    pub existing: Option<String>,
    /// Sample lines matching the regex / sample total.
    pub matched: usize,
    pub sample: usize,
}

/// Proposes a regex for `lines`. `None` if there are no non-empty lines or
/// no structure better than "everything is the message" is found.
pub fn detect<'a>(
    lines: impl IntoIterator<Item = &'a str>,
    profiles: &[LogProfile],
) -> Option<Detection> {
    // Sample spread over the whole log: the beginning is usually the program
    // startup (traces, warnings) and doesn't represent the usual format.
    let all: Vec<&str> = lines.into_iter().filter(|l| !l.trim().is_empty()).collect();
    let step = all.len().div_ceil(SAMPLE).max(1);
    let sample: Vec<&str> = all.iter().step_by(step).copied().collect();
    if sample.is_empty() {
        return None;
    }
    if let Some(d) = best_existing(&sample, profiles) {
        return Some(d);
    }
    let main = main_lines(&sample);
    // With a date at the start and the level at a fixed position, the
    // space-based analysis is finer than a weak delimiter (e.g. a single
    // ` - ` per line).
    let pattern = infer_spaced(&main, true)
        .or_else(|| infer_delimited(&main))
        .or_else(|| infer_spaced(&main, false))?;
    let re = Regex::new(&pattern).ok()?;
    let columns: Vec<String> = re.capture_names().flatten().map(String::from).collect();
    let matched = sample.iter().filter(|l| re.is_match(l)).count();
    Some(Detection {
        pattern,
        columns,
        existing: None,
        matched,
        sample: sample.len(),
    })
}

// ---------- 1. existing profiles ----------

/// The best matching profile: almost every line and at least 80 % of its
/// columns filled (this way the generic one, which matches everything,
/// doesn't win with logs that aren't its own).
fn best_existing(sample: &[&str], profiles: &[LogProfile]) -> Option<Detection> {
    let mut best: Option<(f32, Detection)> = None;
    for p in profiles {
        let Ok(c) = compile_profile(p) else { continue };
        if c.columns.len() < 2 {
            continue;
        }
        let mut matched = 0;
        let mut filled = 0.0;
        for line in sample {
            if let Some(caps) = c.regex.captures(line) {
                matched += 1;
                let n = c
                    .columns
                    .iter()
                    .filter(|col| {
                        caps.name(col)
                            .is_some_and(|m| !m.as_str().trim().is_empty())
                    })
                    .count();
                filled += n as f32 / c.columns.len() as f32;
            }
        }
        if matched == 0 {
            continue;
        }
        let rate = matched as f32 / sample.len() as f32;
        let fill = filled / matched as f32;
        // On equal fit the profile with more columns wins (Spring Boot over
        // the generic one, which also matches those lines).
        let score = rate * fill + 0.001 * c.columns.len() as f32;
        if rate >= 0.9 && fill >= 0.8 && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((
                score,
                Detection {
                    pattern: p.pattern.clone(),
                    columns: c.columns.clone(),
                    existing: Some(p.name.clone()),
                    matched,
                    sample: sample.len(),
                },
            ));
        }
    }
    best.map(|(_, d)| d)
}

// ---------- 2. main lines and prefix/suffix ----------

/// "Shape" of the start of a line: digits become 9, letters become a, the
/// rest stays as is.
fn start_shape(line: &str) -> String {
    line.chars()
        .take(3)
        .map(|c| {
            if c.is_ascii_digit() {
                '9'
            } else if c.is_alphabetic() {
                'a'
            } else {
                c
            }
        })
        .collect()
}

/// Lines that start like most of them: the rest are usually continuations
/// of multiline entries (traces, long SQL) and are useless for inferring.
fn main_lines<'a>(sample: &[&'a str]) -> Vec<&'a str> {
    // Indented lines are almost always continuations (`at …` of a trace):
    // they don't count when choosing the shape, unless all of them are.
    let unindented = sample
        .iter()
        .filter(|l| !l.starts_with(char::is_whitespace))
        .count();
    let mut counts: HashMap<String, usize> = HashMap::new();
    for l in sample {
        if unindented == 0 || !l.starts_with(char::is_whitespace) {
            *counts.entry(start_shape(l)).or_default() += 1;
        }
    }
    let Some((shape, _)) = counts.into_iter().max_by_key(|(_, n)| *n) else {
        return sample.to_vec();
    };
    sample
        .iter()
        .copied()
        .filter(|l| start_shape(l) == shape)
        .collect()
}

/// Common punctuation prefix (e.g. `##|`), without letters or digits.
fn common_prefix(lines: &[&str]) -> String {
    let first = lines[0];
    let mut len = first
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric() || c.is_whitespace())
        .map_or(first.len(), |(i, _)| i);
    for l in lines {
        while len > 0 && !l.starts_with(&first[..len]) {
            len = first[..len].char_indices().last().map_or(0, |(i, _)| i);
        }
    }
    first[..len].to_string()
}

/// Common punctuation suffix (e.g. `|##`) present in most lines.
fn common_suffix(lines: &[&str]) -> String {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for l in lines {
        let t = l.trim_end();
        let start = t
            .char_indices()
            .rev()
            .take_while(|(_, c)| !c.is_alphanumeric() && !c.is_whitespace())
            .last()
            .map_or(t.len(), |(i, _)| i);
        let suf = &t[start..];
        if suf.len() >= 2 {
            *counts.entry(suf).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .filter(|(_, n)| *n as f32 >= lines.len() as f32 * 0.5)
        .max_by_key(|(_, n)| *n)
        .map(|(s, _)| s.to_string())
        .unwrap_or_default()
}

// ---------- value classification ----------

/// Recognized date/time formats (whole value).
const TIMESTAMPS: &[&str] = &[
    r"\d{4}[-/.]\d{2}[-/.]\d{2}[ T]\d{2}:\d{2}:\d{2}(?:[.,:]\d+)?(?:Z|[+-]\d{2}:?\d{2})?",
    r"\d{2}[-/.]\d{2}[-/.]\d{4}[ T]\d{2}:\d{2}:\d{2}(?:[.,:]\d+)?",
    r"\d{2}/[A-Za-z]{3}/\d{4}:\d{2}:\d{2}:\d{2} [+-]\d{4}",
    r"[A-Za-z]{3} +\d{1,2} \d{2}:\d{2}:\d{2}",
    r"\d{2}:\d{2}:\d{2}(?:[.,:]\d+)?",
];

const LEVELS: &[&str] = &[
    "TRACE", "DEBUG", "INFO", "NOTICE", "WARN", "WARNING", "ERROR", "SEVERE", "CRITICAL", "FATAL",
    "VRB", "DBG", "INF", "WRN", "ERR", "FTL",
];

fn is_level(v: &str) -> bool {
    LEVELS.iter().any(|l| l.eq_ignore_ascii_case(v))
}

/// Column kind inferred from its values.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Timestamp(String),
    Level(Vec<String>),
    Ip,
    Number,
    Logger,
    Text,
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Kind::Timestamp(_) => "timestamp",
            Kind::Level(_) => "level",
            Kind::Ip => "ip",
            Kind::Number => "number",
            Kind::Logger => "logger",
            Kind::Text => "col",
        }
    }
}

fn full(re: &str) -> Regex {
    Regex::new(&format!("^(?:{re})$")).expect("valid internal regex")
}

/// Classifies a column by looking at its non-empty values.
fn classify(values: &[&str]) -> Kind {
    let vals: Vec<&str> = values
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .collect();
    if vals.is_empty() {
        return Kind::Text;
    }
    let share = |f: &dyn Fn(&str) -> bool| {
        vals.iter().filter(|v| f(v)).count() as f32 / vals.len() as f32 >= MIN_SHARE
    };
    for ts in TIMESTAMPS {
        let re = full(ts);
        if share(&|v| re.is_match(v)) {
            return Kind::Timestamp(ts.to_string());
        }
    }
    if share(&|v| is_level(v)) {
        let mut seen: Vec<String> = Vec::new();
        for v in &vals {
            if is_level(v) && !seen.iter().any(|s| s == v) {
                seen.push(v.to_string());
            }
        }
        // Longest first: `WARNING` before `WARN`.
        seen.sort_by_key(|s| std::cmp::Reverse(s.len()));
        return Kind::Level(seen);
    }
    let ip = full(r"\d{1,3}(?:\.\d{1,3}){3}");
    if share(&|v| ip.is_match(v)) {
        return Kind::Ip;
    }
    if share(&|v| v.chars().all(|c| c.is_ascii_digit())) {
        return Kind::Number;
    }
    let logger = full(r"[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)+");
    if share(&|v| logger.is_match(v)) {
        return Kind::Logger;
    }
    Kind::Text
}

/// Unique names: `level`, `level2`… and `col1`, `col2`… for text.
fn unique_names(kinds: &[Kind], msg: Option<usize>) -> Vec<String> {
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut col = 0;
    kinds
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let base = if Some(i) == msg {
                "msg".to_string()
            } else if *k == Kind::Text {
                col += 1;
                format!("col{col}")
            } else {
                k.name().to_string()
            };
            let n = used.entry(base.clone()).or_default();
            *n += 1;
            if *n == 1 { base } else { format!("{base}{n}") }
        })
        .collect()
}

// ---------- 2b. delimited logs ----------

const DELIMITERS: &[&str] = &["~~", "\t", " | ", "|", ";", " - ", ","];

/// Delimiter appearing the same number of times (≥1) in almost every line.
/// Returns (delimiter, number of occurrences).
fn find_delimiter(bodies: &[&str]) -> Option<(&'static str, usize)> {
    let mut best: Option<(&'static str, usize, f32)> = None;
    for d in DELIMITERS {
        let mut counts: HashMap<usize, usize> = HashMap::new();
        for b in bodies {
            *counts.entry(b.matches(d).count()).or_default() += 1;
        }
        let Some((&k, &n)) = counts
            .iter()
            .filter(|(k, _)| **k > 0)
            .max_by_key(|(_, n)| **n)
        else {
            continue;
        };
        let share = n as f32 / bodies.len() as f32;
        if share >= MIN_SHARE
            && best.is_none_or(|(_, bk, bs)| share > bs || (share == bs && k > bk))
        {
            best = Some((d, k, share));
        }
    }
    best.map(|(d, k, _)| (d, k))
}

fn infer_delimited(lines: &[&str]) -> Option<String> {
    let prefix = common_prefix(lines);
    let suffix = common_suffix(lines);
    let bodies: Vec<&str> = lines
        .iter()
        .map(|l| {
            let b = l.strip_prefix(prefix.as_str()).unwrap_or(l).trim_end();
            b.strip_suffix(suffix.as_str()).unwrap_or(b)
        })
        .collect();
    let (delim, k) = find_delimiter(&bodies)?;
    let rows: Vec<Vec<&str>> = bodies
        .iter()
        .map(|b| b.splitn(k + 1, delim).collect::<Vec<_>>())
        .filter(|f| f.len() == k + 1)
        .collect();
    let kinds: Vec<Kind> = (0..=k)
        .map(|i| classify(&rows.iter().map(|r| r[i]).collect::<Vec<_>>()))
        .collect();
    // The message: the first text column after the level; without a level,
    // the text column with the most content on average.
    let avg_len = |i: usize| rows.iter().map(|r| r[i].trim().len()).sum::<usize>() as f32;
    let level = kinds.iter().position(|k| matches!(k, Kind::Level(_)));
    let msg = level
        .and_then(|l| (l + 1..=k).find(|&i| kinds[i] == Kind::Text))
        .or_else(|| {
            (0..=k)
                .filter(|&i| kinds[i] == Kind::Text)
                .max_by(|&a, &b| avg_len(a).total_cmp(&avg_len(b)))
        });
    let names = unique_names(&kinds, msg);

    let d = regex::escape(delim.trim());
    let not_delim = match delim.trim().chars().next() {
        Some(c) => format!("[^{}]", regex::escape(&c.to_string())),
        None => r"[^\t]".to_string(), // tab
    };
    let sep = if delim.trim().is_empty() {
        r"\t".to_string()
    } else {
        format!(r"\s*{d}\s*")
    };
    let field = |i: usize| -> String {
        let name = &names[i];
        let body = match &kinds[i] {
            Kind::Timestamp(ts) => ts.clone(),
            Kind::Level(levels) => format!(
                "{}|",
                levels
                    .iter()
                    .map(|l| regex::escape(l))
                    .collect::<Vec<_>>()
                    .join("|")
            ),
            Kind::Ip => r"(?:\d{1,3}(?:\.\d{1,3}){3})?".to_string(),
            Kind::Number => r"\d*".to_string(),
            Kind::Logger => r"\S*".to_string(),
            Kind::Text if Some(i) == msg => ".*?".to_string(),
            Kind::Text => format!("{not_delim}*?"),
        };
        format!("(?P<{name}>{body})")
    };
    // After the message, the rest is optional: the first line of a multiline
    // entry doesn't carry the final fields or the suffix.
    let split = msg.unwrap_or(k);
    let mut pattern = format!("^{}\\s*", regex::escape(&prefix));
    for i in 0..=split {
        if i > 0 {
            pattern.push_str(&sep);
        }
        pattern.push_str(&field(i));
    }
    let mut tail = String::new();
    for i in split + 1..=k {
        tail.push_str(&sep);
        tail.push_str(&field(i));
    }
    if !suffix.is_empty() {
        tail.push_str(&format!(r"\s*{}", regex::escape(&suffix)));
    }
    if !tail.is_empty() {
        pattern.push_str(&format!("(?:{tail})?"));
    }
    pattern.push_str(r"\s*$");
    Some(pattern)
}

// ---------- 3. space separated logs ----------

/// Date at the start + bracketed fields / numbers / level / logger at fixed
/// positions, and the rest as the message.
/// With `strict`, only if there is a date at the start *and* the level at a
/// fixed position.
fn infer_spaced(lines: &[&str], strict: bool) -> Option<String> {
    let token_re = Regex::new(r"\[[^\]]*\]|\S+").expect("valid internal regex");
    // Date at the start (with or without brackets).
    let mut ts_pat: Option<String> = None;
    for ts in TIMESTAMPS {
        for bracketed in [false, true] {
            let p = if bracketed {
                format!(r"\[{ts}\]")
            } else {
                ts.to_string()
            };
            let re = Regex::new(&format!("^{p}")).expect("valid internal regex");
            let n = lines.iter().filter(|l| re.is_match(l)).count();
            if ts_pat.is_none() && n as f32 >= lines.len() as f32 * MIN_SHARE {
                ts_pat = Some(p);
            }
        }
    }
    let ts_re = ts_pat
        .as_ref()
        .map(|p| Regex::new(&format!("^{p}")).expect("valid internal regex"));
    let rests: Vec<&str> = lines
        .iter()
        .map(|l| match &ts_re {
            Some(re) => re.find(l).map_or(*l, |m| &l[m.end()..]),
            None => l,
        })
        .collect();
    // Tokens after the date up to the level: level position shared by almost
    // every line.
    let toks: Vec<Vec<&str>> = rests
        .iter()
        .map(|r| token_re.find_iter(r).take(6).map(|m| m.as_str()).collect())
        .collect();
    let mut level_at: HashMap<usize, usize> = HashMap::new();
    for t in &toks {
        if let Some(i) = t
            .iter()
            .position(|x| is_level(x.trim_matches(|c| c == '[' || c == ']' || c == ':')))
        {
            *level_at.entry(i).or_default() += 1;
        }
    }
    let level_pos = level_at
        .into_iter()
        .filter(|(_, n)| *n as f32 >= lines.len() as f32 * MIN_SHARE)
        .max_by_key(|(_, n)| *n)
        .map(|(i, _)| i);
    if (ts_pat.is_none() && level_pos.is_none())
        || (strict && (ts_pat.is_none() || level_pos.is_none()))
    {
        return None;
    }
    let mut pattern = String::from("^");
    let mut names: Vec<String> = Vec::new();
    let mut push = |pattern: &mut String, name: &str, body: &str| {
        let mut n = name.to_string();
        let mut k = 1;
        while names.contains(&n) {
            k += 1;
            n = format!("{name}{k}");
        }
        pattern.push_str(&format!("(?P<{n}>{body})"));
        names.push(n);
    };
    if let Some(p) = &ts_pat {
        if let Some(inner) = p.strip_prefix(r"\[").and_then(|x| x.strip_suffix(r"\]")) {
            pattern.push_str(r"\[");
            push(&mut pattern, "timestamp", inner);
            pattern.push_str(r"\]");
        } else {
            push(&mut pattern, "timestamp", p);
        }
    }
    if let Some(lp) = level_pos {
        for i in 0..=lp {
            let col: Vec<&str> = toks.iter().filter_map(|t| t.get(i).copied()).collect();
            pattern.push_str(r"\s+");
            if i == lp {
                let lv: Vec<&str> = col
                    .iter()
                    .map(|x| x.trim_matches(|c| c == '[' || c == ']' || c == ':'))
                    .collect();
                let bracket = col.iter().filter(|x| x.starts_with('[')).count() * 2 > col.len();
                let Kind::Level(levels) = classify(&lv) else {
                    return None;
                };
                let alt = levels
                    .iter()
                    .map(|l| regex::escape(l))
                    .collect::<Vec<_>>()
                    .join("|");
                if bracket {
                    pattern.push_str(r"\[");
                    push(&mut pattern, "level", &alt);
                    pattern.push_str(r"\]");
                } else {
                    push(&mut pattern, "level", &alt);
                }
            } else if col.iter().filter(|x| x.starts_with('[')).count() as f32
                >= col.len() as f32 * MIN_SHARE
            {
                pattern.push_str(r"\[");
                push(&mut pattern, "thread", r"[^\]]*");
                pattern.push_str(r"\]");
            } else {
                let kind = classify(&col);
                let body = match kind {
                    Kind::Number => r"\d+",
                    _ => r"\S+",
                };
                push(&mut pattern, kind.name(), body);
            }
        }
        // Logger after the level if there almost always is one (e.g. `com.x.Y`).
        let after: Vec<&str> = toks.iter().filter_map(|t| t.get(lp + 1).copied()).collect();
        if classify(&after) == Kind::Logger {
            pattern.push_str(r"\s+");
            push(&mut pattern, "logger", r"\S+");
        }
    }
    // Typical separators before the message: ` - `, `: `.
    pattern.push_str(r"\s*(?:-\s+|:\s+)?");
    push(&mut pattern, "msg", ".*");
    pattern.push('$');
    Some(pattern)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::profile::builtin_profiles;

    fn uda_lines() -> Vec<String> {
        let mut v = Vec::new();
        for i in 0..40 {
            let level = ["INFO", "DEBUG", "WARN", "ERROR"][i % 4];
            let user = if i % 3 == 0 { "" } else { "USR01" };
            v.push(format!(
                "##| 2026/09/28 10:15:{:02}:{:03} ~~ {} ~~ 10.0.0.{} ~~ {user} ~~  ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ {} ~~ com.example.Svc{} ~~ {level} ~~ Message number {i} with text ~~  |##",
                i % 60,
                i * 7 % 1000,
                1000 + i,
                i % 250,
                i % 5,
                i % 3
            ));
            if i % 10 == 0 {
                v.push("    at com.example.Svc.method(Svc.java:42)".to_string());
            }
        }
        v
    }

    #[test]
    fn detects_uda_like_delimited_logs() {
        let lines = uda_lines();
        // No profiles: it must infer the format on its own.
        let d = detect(lines.iter().map(String::as_str), &[]).unwrap();
        assert!(d.existing.is_none());
        for col in ["timestamp", "level", "ip", "logger", "msg"] {
            assert!(
                d.columns.contains(&col.to_string()),
                "{col} in {:?}",
                d.columns
            );
        }
        let re = Regex::new(&d.pattern).unwrap();
        let line1 = lines
            .iter()
            .find(|l| l.contains("Message number 1 "))
            .unwrap();
        let caps = re.captures(line1).unwrap();
        assert_eq!(&caps["timestamp"], "2026/09/28 10:15:01:007");
        assert_eq!(&caps["level"], "DEBUG");
        assert_eq!(&caps["msg"], "Message number 1 with text");
        // Every main line matches (not the continuation ones).
        assert_eq!(d.matched, 40);
        // First line of a multiline entry: no closing part.
        let open = "##| 2026/09/28 10:16:00:000 ~~ 1 ~~ 10.0.0.1 ~~ U ~~  ~~ app01 ~~ Server1 ~~ Trace Subsystem ~~ 0 ~~ com.example.Dao ~~ DEBUG ~~ SELECT *";
        assert_eq!(&re.captures(open).unwrap()["msg"], "SELECT *");
    }

    #[test]
    fn prefers_an_existing_profile_that_fits() {
        let lines: Vec<String> = (0..30)
            .map(|i| format!("2026-09-26 10:00:{:02}.{:03}  INFO {} --- [main] com.example.MyApp : Startup {i}", i, i, 1000 + i))
            .collect();
        let d = detect(lines.iter().map(String::as_str), &builtin_profiles()).unwrap();
        assert_eq!(d.existing.as_deref(), Some("Spring Boot"));
        assert_eq!(d.matched, 30);
    }

    #[test]
    fn detects_space_separated_logs() {
        let lines: Vec<String> = (0..30)
            .map(|i| {
                let level = if i % 2 == 0 { "INFO" } else { "WARNING" };
                format!(
                    "10:00:{:02}.{:03} [worker-{}] {level} com.example.Job - step {i} done",
                    i,
                    i,
                    i % 4
                )
            })
            .collect();
        let d = detect(lines.iter().map(String::as_str), &builtin_profiles()).unwrap();
        assert!(d.existing.is_none(), "{:?}", d.existing);
        let re = Regex::new(&d.pattern).unwrap();
        let caps = re.captures(&lines[1]).unwrap();
        assert_eq!(&caps["timestamp"], "10:00:01.001");
        assert_eq!(&caps["thread"], "worker-1");
        assert_eq!(&caps["level"], "WARNING");
        assert_eq!(&caps["logger"], "com.example.Job");
        assert_eq!(&caps["msg"], "step 1 done");
        assert_eq!(d.matched, 30);
    }

    #[test]
    fn free_text_gives_nothing() {
        let lines = [
            "hello, how are you",
            "this has no structure",
            "no dates and no levels",
        ];
        assert!(detect(lines, &[]).is_none());
    }

    /// With real logs from the folder in `LOGVIEWER_SAMPLE_LOGS` (`Logs` by
    /// default), if it exists:
    /// `cargo test detect_real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn detect_real_logs() {
        let dir = std::env::var("LOGVIEWER_SAMPLE_LOGS").unwrap_or_else(|_| "Logs".to_string());
        let Ok(dir) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in dir.flatten() {
            let data = std::fs::read(entry.path()).unwrap_or_default();
            let text = String::from_utf8_lossy(&data);
            let lines: Vec<&str> = text.lines().collect();
            let d = detect(lines.iter().copied(), &[]);
            let all = d
                .as_ref()
                .and_then(|d| Regex::new(&d.pattern).ok())
                .map(|re| {
                    lines
                        .iter()
                        .filter(|l| !l.trim().is_empty() && re.is_match(l))
                        .count()
                });
            let total = lines.iter().filter(|l| !l.trim().is_empty()).count();
            println!(
                "{:?}: {:?} matches {:?}/{total}",
                entry.file_name(),
                d.map(|d| d.columns),
                all
            );
        }
    }
}
