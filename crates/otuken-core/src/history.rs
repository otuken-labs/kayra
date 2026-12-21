use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::fs_utils::expand_tilde;

/// A single entry recorded in `~/.local/state/kayra/history.log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub timestamp: String,
    pub action: String,
    pub status: String,
    pub details: String,
}

impl HistoryEntry {
    /// Create a new entry stamped with the current UTC timestamp.
    #[must_use]
    pub fn now(
        action: impl Into<String>,
        status: impl Into<String>,
        details: impl Into<String>,
    ) -> Self {
        Self {
            timestamp: utc_timestamp_now(),
            action: action.into(),
            status: status.into(),
            details: details.into(),
        }
    }

    /// Format as a single pipe-delimited log line.
    #[must_use]
    pub fn format_line(&self) -> String {
        let clean = |s: &str| s.replace(['\n', '\r', '|'], " ").trim().to_string();
        format!(
            "{} | {} | {} | {}",
            clean(&self.timestamp),
            clean(&self.action),
            clean(&self.status),
            clean(&self.details)
        )
    }

    /// Parse a pipe-delimited log line back into a [`HistoryEntry`].
    #[must_use]
    pub fn parse_line(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut parts = trimmed.splitn(4, " | ");
        let timestamp = parts.next()?.trim().to_string();
        let action = parts.next()?.trim().to_string();
        let status = parts.next()?.trim().to_string();
        let details = parts.next()?.trim().to_string();
        Some(Self {
            timestamp,
            action,
            status,
            details,
        })
    }
}

/// Default path for the Kayra operation history log (`~/.local/state/kayra/history.log`).
#[must_use]
pub fn default_history_path() -> PathBuf {
    expand_tilde("~/.local/state/kayra/history.log")
}

/// Append a [`HistoryEntry`] to `path`, creating parent directories if needed.
pub fn append_entry(path: &Path, entry: &HistoryEntry) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!(
                "failed to create history log directory {}",
                parent.display()
            )
        })?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("failed to open history log {}", path.display()))?;
    writeln!(file, "{}", entry.format_line())
        .with_context(|| format!("failed to write history log {}", path.display()))?;
    Ok(())
}

/// Read up to `limit` most recent history entries from `path` (oldest-to-newest order).
pub fn read_recent(path: &Path, limit: usize) -> Result<Vec<HistoryEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let content = fs::read_to_string(path)
        .with_context(|| format!("failed to read history log {}", path.display()))?;
    let all: Vec<HistoryEntry> = content
        .lines()
        .filter_map(HistoryEntry::parse_line)
        .collect();
    if limit == 0 || all.len() <= limit {
        return Ok(all);
    }
    Ok(all[all.len() - limit..].to_vec())
}

/// Format current UTC wall-clock time as ISO-8601 (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
pub fn utc_timestamp_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_unix_timestamp(secs)
}

/// Convert Unix epoch seconds to ISO-8601 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
pub fn format_unix_timestamp(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Howard Hinnant's civil-from-days algorithm for non-negative days since 1970-01-01.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
const fn civil_from_days(days_since_epoch: u64) -> (i64, u32, u32) {
    let z = days_since_epoch as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_known_unix_timestamps() {
        assert_eq!(format_unix_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_unix_timestamp(1_767_225_600), "2026-01-01T00:00:00Z");
    }

    #[test]
    fn round_trips_history_entries() {
        let entry = HistoryEntry {
            timestamp: "2026-12-21T08:00:00Z".into(),
            action: "update".into(),
            status: "ok".into(),
            details: "brew-formulae:ok, mise:ok".into(),
        };
        let line = entry.format_line();
        assert_eq!(
            line,
            "2026-12-21T08:00:00Z | update | ok | brew-formulae:ok, mise:ok"
        );
        let parsed = HistoryEntry::parse_line(&line).expect("line should parse");
        assert_eq!(parsed, entry);
    }

    #[test]
    fn appends_and_reads_recent_entries() {
        let tmp =
            std::env::temp_dir().join(format!("kayra-history-test-{}.log", std::process::id()));
        let _ = fs::remove_file(&tmp);

        for i in 1..=5 {
            let entry = HistoryEntry {
                timestamp: format!("2026-12-21T08:0{i}:00Z"),
                action: "update".into(),
                status: "ok".into(),
                details: format!("run #{i}"),
            };
            append_entry(&tmp, &entry).expect("append should succeed");
        }

        let recent = read_recent(&tmp, 2).expect("read should succeed");
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].details, "run #4");
        assert_eq!(recent[1].details, "run #5");

        let _ = fs::remove_file(&tmp);
    }
}
