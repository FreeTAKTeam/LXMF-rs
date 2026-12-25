//! What the checks found: one line per check, the times, and the same as JSON.

use std::time::Duration;

use serde_json::{json, Value};

pub struct Line {
    check: &'static str,
    what: String,
    expected: String,
    observed: String,
    passed: bool,
}

#[derive(Default)]
pub struct Report {
    lines: Vec<Line>,
    times: Vec<(&'static str, Vec<Duration>)>,
    notes: Vec<String>,
    traffic: serde_json::Map<String, Value>,
}

impl Report {
    pub fn line(
        &mut self,
        check: &'static str,
        what: impl Into<String>,
        expected: impl ToString,
        observed: impl ToString,
        passed: bool,
    ) {
        let line = Line {
            check,
            what: what.into(),
            expected: expected.to_string(),
            observed: observed.to_string(),
            passed,
        };
        // Shown at once, because a run over a slow network takes minutes.
        println!("{}", line.text());
        self.lines.push(line);
    }

    /// Passes if both read the same.
    pub fn equal(
        &mut self,
        check: &'static str,
        what: impl Into<String>,
        expected: impl ToString,
        observed: impl ToString,
    ) {
        let (expected, observed) = (expected.to_string(), observed.to_string());
        let passed = expected == observed;
        self.line(check, what, expected, observed, passed);
    }

    /// Details that explain a line, limited to the first few.
    pub fn details(&mut self, context: &str, all: &[String]) {
        const MOST: usize = 5;
        let more = all.len().saturating_sub(MOST);
        let shown = all.iter().take(MOST).map(|detail| format!("{context}: {detail}"));
        self.notes.extend(shown);
        if more > 0 {
            self.notes.push(format!("{context}: and {more} more"));
        }
    }

    pub fn note(&mut self, note: String) {
        self.notes.push(note);
    }

    pub fn times(&mut self, what: &'static str, times: Vec<Duration>) {
        self.times.push((what, times));
    }

    /// The counters of one node, for the JSON result only.
    pub fn traffic(&mut self, node: String, counters: Value) {
        self.traffic.insert(node, counters);
    }

    pub fn passed(&self) -> bool {
        !self.lines.is_empty() && self.lines.iter().all(|line| line.passed)
    }

    pub fn print_summary(&self) {
        println!(
            "\n{:<40}{:>6}{:>10}{:>10}{:>10}{:>10}",
            "ms", "count", "p50", "p95", "p99", "max"
        );
        for (what, times) in &self.times {
            let at = |percent| percentile(times, percent).map_or("-".into(), |t| format!("{t:.1}"));
            let (p50, p95, p99, max) = (at(50), at(95), at(99), at(100));
            println!("{what:<40}{:>6}{p50:>10}{p95:>10}{p99:>10}{max:>10}", times.len());
        }
        if !self.notes.is_empty() {
            println!();
        }
        self.notes.iter().for_each(|note| println!("{note}"));
        let failed = self.lines.iter().filter(|line| !line.passed).count();
        let word = if self.passed() { "PASS" } else { "FAIL" };
        println!("\n{word}: {} of {} lines passed", self.lines.len() - failed, self.lines.len());
    }

    pub fn json(&self) -> Value {
        let lines: Vec<Value> = self
            .lines
            .iter()
            .map(|line| {
                json!({
                    "check": line.check, "what": line.what, "expected": line.expected,
                    "observed": line.observed, "passed": line.passed,
                })
            })
            .collect();
        let times: Vec<Value> = self
            .times
            .iter()
            .map(|(what, times)| {
                let at = |percent| percentile(times, percent);
                json!({
                    "what": what, "count": times.len(), "p50_ms": at(50), "p95_ms": at(95),
                    "p99_ms": at(99), "max_ms": at(100),
                })
            })
            .collect();
        json!({
            "passed": self.passed(), "checks": lines, "times": times, "notes": self.notes,
            "traffic": self.traffic,
        })
    }
}

impl Line {
    fn text(&self) -> String {
        let verdict = if self.passed { "ok" } else { "FAIL" };
        let Self { check, what, expected, observed, .. } = self;
        format!("{check:>3}  {what:<58} {expected:>22} {observed:>22}  {verdict}")
    }
}

pub fn heading() -> String {
    format!("{:>3}  {:<58} {:>22} {:>22}  result", "#", "check", "expected", "observed")
}

/// Nearest rank, in milliseconds.
fn percentile(times: &[Duration], percent: usize) -> Option<f64> {
    let mut sorted = times.to_vec();
    sorted.sort_unstable();
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    sorted.get(rank - 1).map(|time| time.as_secs_f64() * 1e3)
}
