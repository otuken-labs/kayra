use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::fs_utils::expand_tilde;
use crate::history::utc_timestamp_now;
use crate::model::{
    CheckStatus, DiagnosticItem, PlatformKind, TweakCatalog, TweakRule, TweakValueType,
};

/// Result of reading a single OS preference key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    /// Key exists with the given raw string value.
    Value(String),
    /// Key is not currently set in the OS preference store.
    Unset,
    /// Key could not be read due to OS privacy/permission restrictions (e.g. Full Disk Access).
    PermissionDenied(String),
}

/// Platform-specific preference backend abstraction.
pub trait TweakBackend: Send + Sync {
    fn platform(&self) -> PlatformKind;
    fn read(&self, rule: &TweakRule) -> Result<ReadOutcome>;
    fn write_raw(
        &self,
        domain: &str,
        key: &str,
        value_type: TweakValueType,
        value: &str,
        requires_elevation: bool,
    ) -> Result<()>;
    fn delete(&self, domain: &str, key: &str, requires_elevation: bool) -> Result<()>;
    fn restart_service(&self, service: &str) -> Result<()>;

    fn write(&self, rule: &TweakRule) -> Result<()> {
        self.write_raw(
            &rule.domain,
            &rule.key,
            rule.value_type,
            &rule.value,
            rule.requires_elevation,
        )
    }
}

/// Native macOS `defaults` + `killall` backend (zero external crate dependencies).
#[derive(Debug, Default)]
pub struct MacOsDefaultsBackend;

impl MacOsDefaultsBackend {
    fn type_flag(value_type: TweakValueType) -> &'static str {
        match value_type {
            TweakValueType::Bool => "-bool",
            TweakValueType::Int => "-int",
            TweakValueType::Float => "-float",
            TweakValueType::String => "-string",
        }
    }

    fn safari_fda_accessible() -> bool {
        let plist = expand_tilde(
            "~/Library/Containers/com.apple.Safari/Data/Library/Preferences/com.apple.Safari.plist",
        );
        if !plist.exists() {
            // If Safari hasn't created its container plist yet, check container directory readability.
            let dir =
                expand_tilde("~/Library/Containers/com.apple.Safari/Data/Library/Preferences");
            return fs::read_dir(dir).is_ok();
        }
        fs::File::open(plist).is_ok()
    }
}

impl TweakBackend for MacOsDefaultsBackend {
    fn platform(&self) -> PlatformKind {
        PlatformKind::MacOs
    }

    fn read(&self, rule: &TweakRule) -> Result<ReadOutcome> {
        if rule.requires_full_disk_access && !Self::safari_fda_accessible() {
            return Ok(ReadOutcome::PermissionDenied(
                "Full Disk Access required for sandboxed domain (grant access to your terminal in System Settings > Privacy & Security > Full Disk Access)".into(),
            ));
        }

        let output = Command::new("defaults")
            .args(["read", &rule.domain, &rule.key])
            .output()
            .context("failed to execute `defaults read`")?;

        if output.status.success() {
            let val = String::from_utf8_lossy(&output.stdout).trim().to_string();
            return Ok(ReadOutcome::Value(val));
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.contains("does not exist") || stderr.contains("not found") {
            return Ok(ReadOutcome::Unset);
        }
        if rule.requires_full_disk_access
            || stderr.contains("not permitted")
            || stderr.contains("Permission denied")
        {
            return Ok(ReadOutcome::PermissionDenied(format!(
                "permission denied reading {} {}: {stderr}",
                rule.domain, rule.key
            )));
        }

        bail!(
            "`defaults read {} {}` failed: {stderr}",
            rule.domain,
            rule.key
        )
    }

    fn write_raw(
        &self,
        domain: &str,
        key: &str,
        value_type: TweakValueType,
        value: &str,
        requires_elevation: bool,
    ) -> Result<()> {
        let flag = Self::type_flag(value_type);
        let status = if requires_elevation {
            Command::new("sudo")
                .args(["defaults", "write", domain, key, flag, value])
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .status()
                .context("failed to execute `sudo defaults write`")?
        } else {
            Command::new("defaults")
                .args(["write", domain, key, flag, value])
                .status()
                .context("failed to execute `defaults write`")?
        };
        if !status.success() {
            bail!("`defaults write {domain} {key} {flag} {value}` exited with {status}");
        }
        Ok(())
    }

    fn delete(&self, domain: &str, key: &str, requires_elevation: bool) -> Result<()> {
        let output = if requires_elevation {
            Command::new("sudo")
                .args(["defaults", "delete", domain, key])
                .output()
                .context("failed to execute `sudo defaults delete`")?
        } else {
            Command::new("defaults")
                .args(["delete", domain, key])
                .output()
                .context("failed to execute `defaults delete`")?
        };
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("not found") || stderr.contains("does not exist") {
            return Ok(());
        }
        bail!("`defaults delete {domain} {key}` failed: {}", stderr.trim())
    }

    fn restart_service(&self, service: &str) -> Result<()> {
        let _ = Command::new("killall").arg(service).output();
        Ok(())
    }
}

/// Placeholder Linux backend (`gsettings`/`dconf`/`sysctl` planned for Phase 2 / Plan 006).
#[derive(Debug, Default)]
pub struct LinuxStubBackend;

impl TweakBackend for LinuxStubBackend {
    fn platform(&self) -> PlatformKind {
        PlatformKind::Linux
    }

    fn read(&self, _rule: &TweakRule) -> Result<ReadOutcome> {
        Ok(ReadOutcome::PermissionDenied(
            "Linux tweaks backend (gsettings/dconf/sysctl) is planned for Phase 2".into(),
        ))
    }

    fn write_raw(
        &self,
        _domain: &str,
        _key: &str,
        _value_type: TweakValueType,
        _value: &str,
        _requires_elevation: bool,
    ) -> Result<()> {
        bail!("Linux tweaks backend is planned for Phase 2")
    }

    fn delete(&self, _domain: &str, _key: &str, _requires_elevation: bool) -> Result<()> {
        bail!("Linux tweaks backend is planned for Phase 2")
    }

    fn restart_service(&self, _service: &str) -> Result<()> {
        Ok(())
    }
}

/// Placeholder Windows backend (`winreg` planned for Phase 2 / Plan 006).
#[derive(Debug, Default)]
pub struct WindowsStubBackend;

impl TweakBackend for WindowsStubBackend {
    fn platform(&self) -> PlatformKind {
        PlatformKind::Windows
    }

    fn read(&self, _rule: &TweakRule) -> Result<ReadOutcome> {
        Ok(ReadOutcome::PermissionDenied(
            "Windows tweaks backend (winreg) is planned for Phase 2".into(),
        ))
    }

    fn write_raw(
        &self,
        _domain: &str,
        _key: &str,
        _value_type: TweakValueType,
        _value: &str,
        _requires_elevation: bool,
    ) -> Result<()> {
        bail!("Windows tweaks backend is planned for Phase 2")
    }

    fn delete(&self, _domain: &str, _key: &str, _requires_elevation: bool) -> Result<()> {
        bail!("Windows tweaks backend is planned for Phase 2")
    }

    fn restart_service(&self, _service: &str) -> Result<()> {
        Ok(())
    }
}

/// Return the default [`TweakBackend`] for the current host OS.
#[must_use]
pub fn current_backend() -> Box<dyn TweakBackend> {
    match PlatformKind::current() {
        PlatformKind::MacOs => Box::new(MacOsDefaultsBackend),
        PlatformKind::Linux => Box::new(LinuxStubBackend),
        PlatformKind::Windows => Box::new(WindowsStubBackend),
    }
}

/// Compare an OS-reported raw value against a rule's typed target value.
#[must_use]
pub fn values_match(value_type: TweakValueType, actual: &str, target: &str) -> bool {
    let a = actual.trim();
    let t = target.trim();
    match value_type {
        TweakValueType::Bool => {
            normalize_bool(a) == normalize_bool(t) && normalize_bool(t).is_some()
        }
        TweakValueType::Int => {
            a.parse::<i64>().ok() == t.parse::<i64>().ok() && t.parse::<i64>().is_ok()
        }
        TweakValueType::Float => match (a.parse::<f64>(), t.parse::<f64>()) {
            (Ok(x), Ok(y)) => (x - y).abs() < 1e-6,
            _ => false,
        },
        TweakValueType::String => a == t,
    }
}

fn normalize_bool(raw: &str) -> Option<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// Filter tweaks for a platform and optional `--only` / `--skip` CSV filters.
///
/// Each token may be either a category name (e.g. `developer`, `privacy`) or a
/// specific tweak ID (e.g. `dock-autohide`, `finder-show-path-bar`).
pub fn filter_rules<'a>(
    catalog: &'a TweakCatalog,
    platform: PlatformKind,
    only: Option<&str>,
    skip: Option<&str>,
) -> Result<Vec<&'a TweakRule>> {
    let valid_categories: BTreeSet<String> = catalog
        .tweaks
        .iter()
        .map(|r| r.category.to_ascii_lowercase())
        .collect();
    let valid_ids: BTreeSet<String> = catalog
        .tweaks
        .iter()
        .map(|r| r.id.to_ascii_lowercase())
        .collect();

    let parse_tokens = |raw: &str, flag: &str| -> Result<(BTreeSet<String>, BTreeSet<String>)> {
        let mut cats = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            let lower = token.to_ascii_lowercase();
            if valid_categories.contains(&lower) {
                cats.insert(lower);
            } else if valid_ids.contains(&lower) {
                ids.insert(lower);
            } else {
                let valid: Vec<&str> = valid_categories.iter().map(String::as_str).collect();
                bail!(
                    "unknown tweak category or id '{token}' in {flag} (categories: {}; run `kayra tweaks --list` for IDs)",
                    valid.join(", ")
                );
            }
        }
        Ok((cats, ids))
    };

    let only_filter = match only {
        Some(raw) => Some(parse_tokens(raw, "--only")?),
        None => None,
    };
    let (skip_cats, skip_ids) = match skip {
        Some(raw) => parse_tokens(raw, "--skip")?,
        None => (BTreeSet::new(), BTreeSet::new()),
    };

    Ok(catalog
        .tweaks
        .iter()
        .filter(|r| r.platforms.is_empty() || r.platforms.contains(&platform))
        .filter(|r| {
            let cat = r.category.to_ascii_lowercase();
            let id = r.id.to_ascii_lowercase();
            let included = only_filter
                .as_ref()
                .is_none_or(|(cats, ids)| cats.contains(&cat) || ids.contains(&id));
            let excluded = skip_cats.contains(&cat) || skip_ids.contains(&id);
            included && !excluded
        })
        .collect())
}

/// Lossless prior-state record for a single tweak key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TweakBackupEntry {
    pub rule_id: String,
    pub domain: String,
    pub key: String,
    pub value_type: TweakValueType,
    pub requires_elevation: bool,
    pub existed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_value: Option<String>,
    #[serde(default)]
    pub restart_services: Vec<String>,
}

/// Backup file written before `kayra tweaks --apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TweakBackup {
    pub created_at: String,
    pub platform: PlatformKind,
    pub entries: Vec<TweakBackupEntry>,
}

/// Default directory for Kayra state & tweak backups (`~/.local/state/kayra`).
#[must_use]
pub fn default_state_dir() -> PathBuf {
    expand_tilde("~/.local/state/kayra")
}

/// List saved tweak backup files sorted newest-first.
pub fn list_backups(state_dir: &Path) -> Result<Vec<PathBuf>> {
    if !state_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(state_dir)
        .with_context(|| format!("failed to read state directory {}", state_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| name.starts_with("tweaks-backup-"))
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    files.reverse();
    Ok(files)
}

/// Evaluate current OS state vs. desired rules without mutating anything.
#[must_use]
pub fn evaluate_tweaks(backend: &dyn TweakBackend, rules: &[&TweakRule]) -> Vec<DiagnosticItem> {
    rules
        .iter()
        .map(|rule| match backend.read(rule) {
            Ok(ReadOutcome::Value(actual))
                if values_match(rule.value_type, &actual, &rule.value) =>
            {
                DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Ok,
                    message: format!("already set ({actual})"),
                    remediation: None,
                }
            }
            Ok(ReadOutcome::Value(actual)) => DiagnosticItem {
                id: rule.id.clone(),
                label: format!("[{}] {}", rule.category, rule.name),
                status: CheckStatus::Warn,
                message: format!("current={actual} -> target={}", rule.value),
                remediation: Some(format!("kayra tweaks --only {} --apply", rule.category)),
            },
            Ok(ReadOutcome::Unset) => DiagnosticItem {
                id: rule.id.clone(),
                label: format!("[{}] {}", rule.category, rule.name),
                status: CheckStatus::Warn,
                message: format!("unset -> target={}", rule.value),
                remediation: Some(format!("kayra tweaks --only {} --apply", rule.category)),
            },
            Ok(ReadOutcome::PermissionDenied(reason)) => DiagnosticItem {
                id: rule.id.clone(),
                label: format!("[{}] {}", rule.category, rule.name),
                status: CheckStatus::Skipped,
                message: reason,
                remediation: if rule.requires_full_disk_access {
                    Some(
                        "open \"x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles\""
                            .into(),
                    )
                } else {
                    None
                },
            },
            Err(err) => DiagnosticItem {
                id: rule.id.clone(),
                label: format!("[{}] {}", rule.category, rule.name),
                status: CheckStatus::Error,
                message: err.to_string(),
                remediation: None,
            },
        })
        .collect()
}

/// Outcome of applying tweaks with automatic lossless backup.
#[derive(Debug)]
pub struct ApplyOutcome {
    pub backup_path: Option<PathBuf>,
    pub items: Vec<DiagnosticItem>,
    pub applied_count: usize,
    pub failed_count: usize,
}

fn collect_pending_tweaks<'a>(
    backend: &dyn TweakBackend,
    rules: &[&'a TweakRule],
) -> (Vec<(&'a TweakRule, TweakBackupEntry)>, Vec<DiagnosticItem>) {
    let mut pending: Vec<(&'a TweakRule, TweakBackupEntry)> = Vec::new();
    let mut items = Vec::with_capacity(rules.len());

    for &rule in rules {
        match backend.read(rule) {
            Ok(ReadOutcome::Value(actual))
                if values_match(rule.value_type, &actual, &rule.value) =>
            {
                items.push(DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Ok,
                    message: format!("already set ({actual})"),
                    remediation: None,
                });
            }
            Ok(ReadOutcome::Value(actual)) => {
                pending.push((
                    rule,
                    TweakBackupEntry {
                        rule_id: rule.id.clone(),
                        domain: rule.domain.clone(),
                        key: rule.key.clone(),
                        value_type: rule.value_type,
                        requires_elevation: rule.requires_elevation,
                        existed: true,
                        previous_value: Some(actual),
                        restart_services: rule.restart_services.clone(),
                    },
                ));
            }
            Ok(ReadOutcome::Unset) => {
                pending.push((
                    rule,
                    TweakBackupEntry {
                        rule_id: rule.id.clone(),
                        domain: rule.domain.clone(),
                        key: rule.key.clone(),
                        value_type: rule.value_type,
                        requires_elevation: rule.requires_elevation,
                        existed: false,
                        previous_value: None,
                        restart_services: rule.restart_services.clone(),
                    },
                ));
            }
            Ok(ReadOutcome::PermissionDenied(reason)) => {
                items.push(DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Skipped,
                    message: reason,
                    remediation: if rule.requires_full_disk_access {
                        Some(
                        "open \"x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles\""
                            .into(),
                    )
                    } else {
                        None
                    },
                });
            }
            Err(err) => {
                items.push(DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: None,
                });
            }
        }
    }

    (pending, items)
}

/// Apply pending tweaks, capturing exact prior state into a JSON backup before any write.
pub fn apply_tweaks(
    backend: &dyn TweakBackend,
    rules: &[&TweakRule],
    state_dir: &Path,
) -> Result<ApplyOutcome> {
    let (pending, mut items) = collect_pending_tweaks(backend, rules);

    if pending.is_empty() {
        return Ok(ApplyOutcome {
            backup_path: None,
            items,
            applied_count: 0,
            failed_count: 0,
        });
    }

    let ts = utc_timestamp_now().replace([':', '-'], "");
    fs::create_dir_all(state_dir)
        .with_context(|| format!("failed to create state dir {}", state_dir.display()))?;
    let backup_path = state_dir.join(format!("tweaks-backup-{ts}.json"));
    let backup = TweakBackup {
        created_at: utc_timestamp_now(),
        platform: backend.platform(),
        entries: pending.iter().map(|(_, entry)| entry.clone()).collect(),
    };
    fs::write(&backup_path, serde_json::to_string_pretty(&backup)?)
        .with_context(|| format!("failed to write tweak backup {}", backup_path.display()))?;

    let mut services_to_restart = BTreeSet::new();
    let mut applied_count = 0_usize;
    let mut failed_count = 0_usize;

    for (rule, _) in pending {
        match backend.write(rule) {
            Ok(()) => {
                applied_count += 1;
                for svc in &rule.restart_services {
                    services_to_restart.insert(svc.clone());
                }
                items.push(DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Ok,
                    message: format!("applied ({})", rule.value),
                    remediation: None,
                });
            }
            Err(err) => {
                failed_count += 1;
                items.push(DiagnosticItem {
                    id: rule.id.clone(),
                    label: format!("[{}] {}", rule.category, rule.name),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: None,
                });
            }
        }
    }

    for svc in services_to_restart {
        let _ = backend.restart_service(&svc);
    }

    Ok(ApplyOutcome {
        backup_path: Some(backup_path),
        items,
        applied_count,
        failed_count,
    })
}

/// Outcome of reverting tweaks from a saved JSON backup.
#[derive(Debug)]
pub struct RevertOutcome {
    pub items: Vec<DiagnosticItem>,
    pub restored_count: usize,
    pub failed_count: usize,
}

/// Restore prior preference values (and delete previously unset keys) from `backup_path`.
pub fn revert_tweaks(backend: &dyn TweakBackend, backup_path: &Path) -> Result<RevertOutcome> {
    let raw = fs::read_to_string(backup_path)
        .with_context(|| format!("failed to read tweak backup {}", backup_path.display()))?;
    let backup: TweakBackup = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse tweak backup {}", backup_path.display()))?;

    let mut services_to_restart = BTreeSet::new();
    let mut items = Vec::with_capacity(backup.entries.len());
    let mut restored_count = 0_usize;
    let mut failed_count = 0_usize;

    for entry in &backup.entries {
        let res = if entry.existed {
            match &entry.previous_value {
                Some(prev) => backend.write_raw(
                    &entry.domain,
                    &entry.key,
                    entry.value_type,
                    prev,
                    entry.requires_elevation,
                ),
                None => bail!(
                    "backup entry '{}' marked existed=true without previous_value",
                    entry.rule_id
                ),
            }
        } else {
            backend.delete(&entry.domain, &entry.key, entry.requires_elevation)
        };

        match res {
            Ok(()) => {
                restored_count += 1;
                for svc in &entry.restart_services {
                    services_to_restart.insert(svc.clone());
                }
                let msg = if entry.existed {
                    format!(
                        "restored prior value ({})",
                        entry.previous_value.as_deref().unwrap_or("")
                    )
                } else {
                    "deleted previously unset key".into()
                };
                items.push(DiagnosticItem {
                    id: entry.rule_id.clone(),
                    label: format!("{} {}", entry.domain, entry.key),
                    status: CheckStatus::Ok,
                    message: msg,
                    remediation: None,
                });
            }
            Err(err) => {
                failed_count += 1;
                items.push(DiagnosticItem {
                    id: entry.rule_id.clone(),
                    label: format!("{} {}", entry.domain, entry.key),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: None,
                });
            }
        }
    }

    for svc in services_to_restart {
        let _ = backend.restart_service(&svc);
    }

    Ok(RevertOutcome {
        items,
        restored_count,
        failed_count,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::*;
    use crate::catalog::load_tweaks;

    #[derive(Default)]
    struct MockBackend {
        store: Mutex<BTreeMap<(String, String), String>>,
        denied_domains: BTreeSet<String>,
        restarted: Mutex<Vec<String>>,
    }

    impl MockBackend {
        fn set(&self, domain: &str, key: &str, value: &str) {
            self.store
                .lock()
                .expect("lock")
                .insert((domain.into(), key.into()), value.into());
        }

        fn get(&self, domain: &str, key: &str) -> Option<String> {
            self.store
                .lock()
                .expect("lock")
                .get(&(domain.into(), key.into()))
                .cloned()
        }
    }

    impl TweakBackend for MockBackend {
        fn platform(&self) -> PlatformKind {
            PlatformKind::MacOs
        }

        fn read(&self, rule: &TweakRule) -> Result<ReadOutcome> {
            if self.denied_domains.contains(&rule.domain) {
                return Ok(ReadOutcome::PermissionDenied("FDA required".into()));
            }
            Ok(match self.get(&rule.domain, &rule.key) {
                Some(v) => ReadOutcome::Value(v),
                None => ReadOutcome::Unset,
            })
        }

        fn write_raw(
            &self,
            domain: &str,
            key: &str,
            _value_type: TweakValueType,
            value: &str,
            _requires_elevation: bool,
        ) -> Result<()> {
            self.set(domain, key, value);
            Ok(())
        }

        fn delete(&self, domain: &str, key: &str, _requires_elevation: bool) -> Result<()> {
            self.store
                .lock()
                .expect("lock")
                .remove(&(domain.into(), key.into()));
            Ok(())
        }

        fn restart_service(&self, service: &str) -> Result<()> {
            self.restarted.lock().expect("lock").push(service.into());
            Ok(())
        }
    }

    #[test]
    fn filters_categories_and_rejects_unknown_names() {
        let catalog = load_tweaks(None).expect("catalog should parse");
        let dev = filter_rules(&catalog, PlatformKind::MacOs, Some("developer"), None)
            .expect("developer filter");
        assert!(!dev.is_empty());
        assert!(dev.iter().all(|r| r.category == "developer"));

        let err = filter_rules(&catalog, PlatformKind::MacOs, Some("nonexistent"), None)
            .expect_err("unknown category should fail");
        assert!(err.to_string().contains("unknown tweak category or id"));

        let single = filter_rules(&catalog, PlatformKind::MacOs, Some("dock-autohide"), None)
            .expect("single tweak id filter");
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].id, "dock-autohide");

        let without_one = filter_rules(
            &catalog,
            PlatformKind::MacOs,
            Some("developer"),
            Some("finder-default-list-view"),
        )
        .expect("category minus single id");
        assert!(
            without_one
                .iter()
                .all(|r| r.id != "finder-default-list-view")
        );
    }

    #[test]
    fn apply_writes_lossless_backup_and_revert_restores_and_deletes_unset_keys() {
        let catalog = load_tweaks(None).expect("catalog should parse");
        let rules = filter_rules(&catalog, PlatformKind::MacOs, Some("privacy"), None)
            .expect("privacy rules");

        let mut backend = MockBackend::default();
        // Existing key with old value -> should be restored on revert
        backend.set("com.apple.AdLib", "allowApplePersonalizedAdvertising", "1");
        // CrashReporter key is unset -> existed: false -> should be deleted on revert
        // Safari domain is denied -> should be skipped cleanly without failing the run
        backend.denied_domains.insert("com.apple.Safari".into());

        let tmp_dir =
            std::env::temp_dir().join(format!("kayra-tweaks-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_dir);

        let applied = apply_tweaks(&backend, &rules, &tmp_dir).expect("apply should succeed");
        assert_eq!(applied.failed_count, 0);
        assert_eq!(applied.applied_count, 2);
        assert_eq!(
            backend
                .get("com.apple.AdLib", "allowApplePersonalizedAdvertising")
                .as_deref(),
            Some("false")
        );
        assert_eq!(
            backend
                .get("com.apple.CrashReporter", "DialogType")
                .as_deref(),
            Some("none")
        );

        let backup_path = applied.backup_path.expect("backup file should be created");
        assert!(backup_path.is_file());

        let reverted = revert_tweaks(&backend, &backup_path).expect("revert should succeed");
        assert_eq!(reverted.failed_count, 0);
        assert_eq!(reverted.restored_count, 2);
        assert_eq!(
            backend
                .get("com.apple.AdLib", "allowApplePersonalizedAdvertising")
                .as_deref(),
            Some("1")
        );
        assert_eq!(backend.get("com.apple.CrashReporter", "DialogType"), None);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn matches_macos_bool_and_float_formats() {
        assert!(values_match(TweakValueType::Bool, "1", "true"));
        assert!(values_match(TweakValueType::Bool, "0", "false"));
        assert!(!values_match(TweakValueType::Bool, "1", "false"));
        assert!(values_match(TweakValueType::Float, "0", "0.0"));
        assert!(values_match(TweakValueType::Int, "2", "2"));
    }
}
