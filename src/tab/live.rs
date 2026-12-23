//! Live tailing activity: arrival rate, unseen lines and alerts.

use std::time::{Duration, Instant};

use super::Tab;

impl Tab {
    /// New lines per second arriving to the log (average over the rate
    /// window). Call every frame. It doesn't measure while a read is in
    /// progress (the initial load or a reload aren't arriving lines).
    pub fn lines_per_sec(&mut self) -> f64 {
        let window = self.opts.rate_window;
        let now = Instant::now();
        if self.job.is_some() || self.current_file.is_none() {
            self.rate_samples.clear();
            return 0.0;
        }
        let lines = self.store.lines();
        if self
            .rate_samples
            .back()
            .is_none_or(|(t, _)| now.duration_since(*t) >= Duration::from_millis(250))
        {
            self.rate_samples.push_back((now, lines));
        }
        while self
            .rate_samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > window)
        {
            self.rate_samples.pop_front();
        }
        match (self.rate_samples.front(), self.rate_samples.back()) {
            (Some((t0, l0)), Some((_, l1))) => {
                let dt = now.duration_since(*t0).as_secs_f64();
                if dt < 0.5 {
                    0.0
                } else {
                    l1.saturating_sub(*l0) as f64 / dt
                }
            }
            _ => 0.0,
        }
    }

    /// Have lines arrived since the last time the tab was looked at?
    pub fn has_unseen_lines(&self) -> bool {
        self.job.is_none() && self.store.lines() > self.seen_lines
    }

    /// Changes the alert pattern. Returns the error if it is not a valid
    /// regex (then there is no alert).
    pub fn set_alert(&mut self, pattern: &str) -> Option<String> {
        self.alert_pattern = pattern.to_string();
        self.alert_checked = self.store.len();
        if pattern.trim().is_empty() {
            self.alert_regex = None;
            return None;
        }
        match regex::RegexBuilder::new(pattern.trim())
            .case_insensitive(true)
            .build()
        {
            Ok(re) => {
                self.alert_regex = Some(re);
                None
            }
            Err(e) => {
                self.alert_regex = None;
                Some(e.to_string())
            }
        }
    }

    /// Is the typed alert pattern an invalid regex?
    pub fn alert_invalid(&self) -> bool {
        !self.alert_pattern.trim().is_empty() && self.alert_regex.is_none()
    }

    /// Checks the rows that arrived since the last time: returns the first
    /// one matching the alert (its first line), if any.
    pub fn check_alert(&mut self) -> Option<String> {
        if self.job.is_some() {
            return None;
        }
        let len = self.store.len();
        let from = std::mem::replace(&mut self.alert_checked, len).min(len);
        let re = self.alert_regex.as_ref()?;
        (from..len)
            .filter_map(|i| self.store.row(i))
            .find(|r| re.is_match(r.raw()))
            .map(|r| {
                r.raw()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect()
            })
    }
}
