//! Alaz: Declarative, whitelist-protected developer disk cleanup engine.
//!
//! Enforces three non-negotiable safety invariants:
//! 1. Hard-whitelisted paths are never modified or deleted.
//! 2. Rules are filtered by target platform, maximum risk profile, and optional filters.
//! 3. Dry-run is the default mode; destructive actions require explicit opt-in.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use otuken_core::fs_utils::{expand_tilde, path_size_bytes};
use otuken_core::history::utc_timestamp_now;
use otuken_core::model::{CleanCatalog, CleanRule, PlatformKind, RiskLevel};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

/// Preset cleanup risk profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleanProfile {
    /// Only zero-risk auto-rebuildable caches (`DerivedData`, Gradle, npm, pip, etc.).
    Safe,
    /// Zero and low-risk caches (includes `NuGet`, legacy NDK, etc.).
    Developer,
    /// All rules up to medium risk (includes Xcode Archives).
    Deep,
}

impl CleanProfile {
    #[must_use]
    pub const fn max_risk(self) -> RiskLevel {
        match self {
            Self::Safe => RiskLevel::Zero,
            Self::Developer => RiskLevel::Low,
            Self::Deep => RiskLevel::Medium,
        }
    }
}

/// Optional rule/category filter and pre-delete backup settings for [`AlazEngine`].
#[derive(Debug, Clone, Default)]
pub struct PurgeOptions {
    pub dry_run: bool,
    pub only: Option<String>,
    pub skip: Option<String>,
    pub backup_to: Option<PathBuf>,
}

/// Scan result for a single cleanup rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleScanResult {
    pub id: String,
    pub category: String,
    pub name: String,
    pub risk: RiskLevel,
    pub auto_rebuild: bool,
    pub matched_paths: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_paths: Vec<PathBuf>,
    pub skipped_whitelisted: Vec<PathBuf>,
    pub reclaimable_bytes: u64,
}

/// Manifest entry recorded when `--backup-to` archives a path prior to deletion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifestEntry {
    pub rule_id: String,
    pub original_path: PathBuf,
    pub backup_path: PathBuf,
    pub bytes: u64,
}

/// JSON manifest written to `<backup_dir>/manifest.json` when `--backup-to` is used.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub created_at: String,
    pub profile: CleanProfile,
    pub entries: Vec<BackupManifestEntry>,
}

/// Aggregate result of an Alaz scan or purge pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanSummary {
    pub profile: CleanProfile,
    pub dry_run: bool,
    pub total_reclaimable_bytes: u64,
    pub total_removed_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_dir: Option<PathBuf>,
    pub rules: Vec<RuleScanResult>,
}

/// Core Alaz cleanup engine.
#[derive(Debug, Clone)]
pub struct AlazEngine {
    whitelist: Vec<PathBuf>,
    rules: Vec<CleanRule>,
    platform: PlatformKind,
}

impl AlazEngine {
    /// Build an engine from a loaded [`CleanCatalog`] for the current host platform.
    #[must_use]
    pub fn from_catalog(catalog: CleanCatalog, platform: PlatformKind) -> Self {
        let whitelist = catalog
            .whitelist
            .paths
            .iter()
            .map(|p| expand_tilde(p))
            .collect();
        Self {
            whitelist,
            rules: catalog.rules,
            platform,
        }
    }

    /// Returns `true` if `candidate` matches or lies inside any hard-whitelisted path.
    #[must_use]
    pub fn is_whitelisted(&self, candidate: &Path) -> bool {
        self.whitelist
            .iter()
            .any(|protected| candidate == protected || candidate.starts_with(protected))
    }

    /// Scan all matching rules for the given [`CleanProfile`] without modifying disk.
    #[must_use]
    pub fn scan(&self, profile: CleanProfile) -> CleanSummary {
        self.scan_filtered(profile, None, None)
            .unwrap_or(CleanSummary {
                profile,
                dry_run: true,
                total_reclaimable_bytes: 0,
                total_removed_bytes: 0,
                backup_dir: None,
                rules: Vec::new(),
            })
    }

    /// Scan matching rules for `profile`, optionally filtered by `--only` and `--skip`
    /// (matching rule IDs or categories).
    pub fn scan_filtered(
        &self,
        profile: CleanProfile,
        only: Option<&str>,
        skip: Option<&str>,
    ) -> Result<CleanSummary> {
        let filtered_rules = self.resolve_rules(profile, only, skip)?;
        let mut results = Vec::with_capacity(filtered_rules.len());
        let mut total_reclaimable = 0_u64;

        for rule in filtered_rules {
            let result = self.scan_single_rule(rule);
            total_reclaimable = total_reclaimable.saturating_add(result.reclaimable_bytes);
            results.push(result);
        }

        Ok(CleanSummary {
            profile,
            dry_run: true,
            total_reclaimable_bytes: total_reclaimable,
            total_removed_bytes: 0,
            backup_dir: None,
            rules: results,
        })
    }

    fn resolve_rules(
        &self,
        profile: CleanProfile,
        only: Option<&str>,
        skip: Option<&str>,
    ) -> Result<Vec<&CleanRule>> {
        let max_risk = profile.max_risk();
        let valid_categories: BTreeSet<String> = self
            .rules
            .iter()
            .map(|r| r.category.to_ascii_lowercase())
            .collect();
        let valid_ids: BTreeSet<String> = self
            .rules
            .iter()
            .map(|r| r.id.to_ascii_lowercase())
            .collect();

        let parse_tokens = |raw: &str,
                            flag: &str|
         -> Result<(BTreeSet<String>, BTreeSet<String>)> {
            let mut cats = BTreeSet::new();
            let mut ids = BTreeSet::new();
            for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                let lower = token.to_ascii_lowercase();
                if valid_categories.contains(&lower) {
                    cats.insert(lower);
                } else if valid_ids.contains(&lower) {
                    ids.insert(lower);
                } else {
                    let cats_list: Vec<&str> =
                        valid_categories.iter().map(String::as_str).collect();
                    bail!(
                        "unknown clean category or rule id '{token}' in {flag} (categories: {})",
                        cats_list.join(", ")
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

        Ok(self
            .rules
            .iter()
            .filter(|r| r.platforms.is_empty() || r.platforms.contains(&self.platform))
            .filter(|r| r.risk <= max_risk)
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

    fn scan_single_rule(&self, rule: &CleanRule) -> RuleScanResult {
        let mut matched_paths = Vec::new();
        let mut kept_paths = Vec::new();
        let mut skipped_whitelisted = Vec::new();
        let mut rule_bytes = 0_u64;

        for raw in &rule.paths {
            let expanded = expand_tilde(raw);
            if self.is_whitelisted(&expanded) {
                skipped_whitelisted.push(expanded);
                continue;
            }
            if !expanded.exists() {
                continue;
            }

            if let Some(keep_n) = rule.keep_latest
                && expanded.is_dir()
            {
                let mut children: Vec<PathBuf> = fs::read_dir(&expanded)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();

                children.sort_by(|a, b| {
                    let an = a.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    let bn = b.file_name().and_then(|n| n.to_str()).unwrap_or_default();
                    compare_version_names(an, bn)
                });

                let split_at = children.len().saturating_sub(keep_n);
                for older in &children[..split_at] {
                    if self.is_whitelisted(older) {
                        skipped_whitelisted.push(older.clone());
                    } else {
                        rule_bytes = rule_bytes.saturating_add(path_size_bytes(older));
                        matched_paths.push(older.clone());
                    }
                }
                for newer in &children[split_at..] {
                    kept_paths.push(newer.clone());
                }
            } else {
                rule_bytes = rule_bytes.saturating_add(path_size_bytes(&expanded));
                matched_paths.push(expanded);
            }
        }

        RuleScanResult {
            id: rule.id.clone(),
            category: rule.category.clone(),
            name: rule.name.clone(),
            risk: rule.risk,
            auto_rebuild: rule.auto_rebuild,
            matched_paths,
            kept_paths,
            skipped_whitelisted,
            reclaimable_bytes: rule_bytes,
        }
    }

    /// Purge matched paths for `profile`. When `dry_run` is `true`, no files are deleted.
    pub fn purge(&self, profile: CleanProfile, dry_run: bool) -> Result<CleanSummary> {
        self.purge_with_options(
            profile,
            &PurgeOptions {
                dry_run,
                ..Default::default()
            },
        )
    }

    /// Purge matched paths with optional `--only`/`--skip` filters and `--backup-to` archiving.
    pub fn purge_with_options(
        &self,
        profile: CleanProfile,
        opts: &PurgeOptions,
    ) -> Result<CleanSummary> {
        let mut summary =
            self.scan_filtered(profile, opts.only.as_deref(), opts.skip.as_deref())?;
        summary.dry_run = opts.dry_run;
        if opts.dry_run {
            return Ok(summary);
        }

        let (removed, backup_dir) =
            self.execute_removals(profile, &summary.rules, opts.backup_to.as_deref())?;
        summary.total_removed_bytes = removed;
        summary.backup_dir = backup_dir;
        Ok(summary)
    }

    /// Discover stale Cargo `target/` directories under `root` older than `min_age_days`.
    pub fn scan_rust_targets(&self, root: &Path, min_age_days: u64) -> Result<RuleScanResult> {
        if !root.is_dir() {
            bail!(
                "rust target scan root '{}' does not exist or is not a directory",
                root.display()
            );
        }
        let cutoff = SystemTime::now()
            .checked_sub(Duration::from_secs(min_age_days.saturating_mul(86_400)))
            .unwrap_or(SystemTime::UNIX_EPOCH);

        let mut matched_paths = Vec::new();
        let mut skipped_whitelisted = Vec::new();
        let mut reclaimable_bytes = 0_u64;

        let mut iter = WalkDir::new(root).follow_links(false).into_iter();
        while let Some(entry_res) = iter.next() {
            let Ok(entry) = entry_res else {
                continue;
            };
            if !entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if name == ".git" || name == "node_modules" {
                iter.skip_current_dir();
                continue;
            }
            if name == "target" {
                iter.skip_current_dir();
                let path = entry.path();
                let has_cargo = path
                    .parent()
                    .is_some_and(|parent| parent.join("Cargo.toml").is_file());
                if !has_cargo {
                    continue;
                }
                if self.is_whitelisted(path) {
                    skipped_whitelisted.push(path.to_path_buf());
                    continue;
                }
                let is_stale = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .is_some_and(|mtime| mtime <= cutoff);
                if min_age_days == 0 || is_stale {
                    reclaimable_bytes = reclaimable_bytes.saturating_add(path_size_bytes(path));
                    matched_paths.push(path.to_path_buf());
                }
            }
        }

        Ok(RuleScanResult {
            id: "rust-stale-targets".into(),
            category: "rust".into(),
            name: format!("Stale Rust target/ dirs (>={min_age_days}d)"),
            risk: RiskLevel::Zero,
            auto_rebuild: true,
            matched_paths,
            kept_paths: Vec::new(),
            skipped_whitelisted,
            reclaimable_bytes,
        })
    }

    /// Execute deletions (and optional pre-delete backups) for an explicit slice of scan results.
    pub fn execute_removals(
        &self,
        profile: CleanProfile,
        rules: &[RuleScanResult],
        backup_root: Option<&Path>,
    ) -> Result<(u64, Option<PathBuf>)> {
        let mut backup_dir: Option<PathBuf> = None;
        let mut manifest_entries = Vec::new();

        if let Some(root) = backup_root {
            let has_any = rules.iter().any(|r| !r.matched_paths.is_empty());
            if has_any {
                let ts = utc_timestamp_now().replace([':', '-'], "");
                let dir = root.join(format!("alaz-backup-{ts}"));
                fs::create_dir_all(&dir).with_context(|| {
                    format!("failed to create backup directory {}", dir.display())
                })?;
                backup_dir = Some(dir);
            }
        }

        let mut removed = 0_u64;
        for rule in rules {
            for (idx, path) in rule.matched_paths.iter().enumerate() {
                if self.is_whitelisted(path) || !path.exists() {
                    continue;
                }
                let size = path_size_bytes(path);

                if let Some(ref dir) = backup_dir {
                    let leaf = path.file_name().and_then(|n| n.to_str()).unwrap_or("item");
                    let dest_name = if idx == 0 {
                        leaf.to_string()
                    } else {
                        format!("{idx}-{leaf}")
                    };
                    let dest = dir.join(&rule.id).join(dest_name);
                    copy_path_recursive(path, &dest).with_context(|| {
                        format!(
                            "backup copy failed for {} -> {}; aborting deletion",
                            path.display(),
                            dest.display()
                        )
                    })?;
                    manifest_entries.push(BackupManifestEntry {
                        rule_id: rule.id.clone(),
                        original_path: path.clone(),
                        backup_path: dest,
                        bytes: size,
                    });
                }

                if path.is_dir() {
                    fs::remove_dir_all(path)?;
                } else {
                    fs::remove_file(path)?;
                }
                removed = removed.saturating_add(size);
            }
        }

        if let Some(ref dir) = backup_dir {
            let manifest = BackupManifest {
                created_at: utc_timestamp_now(),
                profile,
                entries: manifest_entries,
            };
            let manifest_path = dir.join("manifest.json");
            fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?).with_context(
                || {
                    format!(
                        "failed to write backup manifest {}",
                        manifest_path.display()
                    )
                },
            )?;
        }

        Ok((removed, backup_dir))
    }
}

/// Natural version-aware string comparator (e.g. `27.1.12297006` > `26.3.11579264` > `9.0.0`).
#[must_use]
pub fn compare_version_names(a: &str, b: &str) -> Ordering {
    let sa: Vec<&str> = a.split(['.', '-', '_']).collect();
    let sb: Vec<&str> = b.split(['.', '-', '_']).collect();

    for (pa, pb) in sa.iter().zip(sb.iter()) {
        let ord = match (pa.parse::<u64>(), pb.parse::<u64>()) {
            (Ok(na), Ok(nb)) => na.cmp(&nb),
            _ => pa.cmp(pb),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    sa.len().cmp(&sb.len()).then_with(|| a.cmp(b))
}

fn copy_path_recursive(src: &Path, dst: &Path) -> Result<()> {
    if src.is_file() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(src, dst)?;
        return Ok(());
    }

    fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src).follow_links(false) {
        let entry = entry?;
        let rel = entry.path().strip_prefix(src)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use otuken_core::model::CleanWhitelist;

    use super::*;

    fn sample_rule(id: &str, category: &str, path: &Path, keep_latest: Option<usize>) -> CleanRule {
        CleanRule {
            id: id.into(),
            category: category.into(),
            name: id.into(),
            description: "test".into(),
            platforms: vec![PlatformKind::current()],
            paths: vec![path.display().to_string()],
            risk: RiskLevel::Zero,
            auto_rebuild: true,
            keep_latest,
        }
    }

    #[test]
    fn hard_whitelist_blocks_protected_paths_even_on_purge() {
        let tmp = std::env::temp_dir().join("otuken-alaz-whitelist-test");
        let protected = tmp.join("protected-cache");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&protected).expect("create protected dir");
        fs::write(protected.join("keep.txt"), b"important").expect("write file");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist {
                paths: vec![protected.display().to_string()],
            },
            rules: vec![sample_rule("test-rule", "test", &protected, None)],
        };

        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
        let result = engine
            .purge(CleanProfile::Safe, false)
            .expect("purge should complete safely");

        assert!(protected.join("keep.txt").exists());
        assert_eq!(result.total_removed_bytes, 0);
        assert_eq!(result.rules[0].skipped_whitelisted.len(), 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dry_run_never_deletes_matched_files() {
        let tmp = std::env::temp_dir().join("otuken-alaz-dryrun-test");
        let cache = tmp.join("build-cache");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&cache).expect("create cache dir");
        fs::write(cache.join("artifact.bin"), vec![0_u8; 4096]).expect("write artifact");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist::default(),
            rules: vec![sample_rule("cache-rule", "test", &cache, None)],
        };

        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
        let summary = engine
            .purge(CleanProfile::Safe, true)
            .expect("dry-run should succeed");

        assert!(summary.dry_run);
        assert_eq!(summary.total_removed_bytes, 0);
        assert!(summary.total_reclaimable_bytes >= 4096);
        assert!(cache.join("artifact.bin").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn keep_latest_preserves_newest_version_directories() {
        let tmp = std::env::temp_dir().join("otuken-alaz-keep-latest-test");
        let ndk = tmp.join("ndk");
        let _ = fs::remove_dir_all(&tmp);
        for ver in ["9.0.0", "25.2.9519653", "26.3.11579264", "27.1.12297006"] {
            let dir = ndk.join(ver);
            fs::create_dir_all(&dir).expect("create version dir");
            fs::write(dir.join("ndk.bin"), vec![1_u8; 1024]).expect("write file");
        }

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist::default(),
            rules: vec![sample_rule("ndk-legacy", "android", &ndk, Some(1))],
        };
        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());

        let summary = engine
            .purge(CleanProfile::Safe, false)
            .expect("purge should succeed");
        assert_eq!(summary.rules[0].kept_paths.len(), 1);
        assert!(ndk.join("27.1.12297006").exists());
        assert!(!ndk.join("26.3.11579264").exists());
        assert!(!ndk.join("9.0.0").exists());
        assert!(summary.total_removed_bytes >= 3072);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn backup_to_copies_files_and_writes_manifest_before_deleting() {
        let tmp = std::env::temp_dir().join("otuken-alaz-backup-test");
        let cache = tmp.join("archive-cache");
        let backup_root = tmp.join("backups");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&cache).expect("create cache dir");
        fs::write(cache.join("dsym.txt"), b"symbols").expect("write file");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist::default(),
            rules: vec![sample_rule("archives", "ios", &cache, None)],
        };
        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());

        let summary = engine
            .purge_with_options(
                CleanProfile::Safe,
                &PurgeOptions {
                    dry_run: false,
                    only: Some("archives".into()),
                    skip: None,
                    backup_to: Some(backup_root),
                },
            )
            .expect("backup+purge should succeed");

        assert!(!cache.exists());
        let backup_dir = summary.backup_dir.expect("backup dir should be recorded");
        assert!(backup_dir.join("manifest.json").is_file());
        assert!(backup_dir.join("archives/archive-cache/dsym.txt").is_file());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn scan_rust_targets_finds_cargo_targets_and_respects_whitelist() {
        let tmp = std::env::temp_dir().join("otuken-alaz-rust-targets-test");
        let _ = fs::remove_dir_all(&tmp);

        let proj_a = tmp.join("proj-a");
        fs::create_dir_all(proj_a.join("target")).expect("create target");
        fs::write(proj_a.join("Cargo.toml"), b"[package]\nname = \"a\"\n").expect("Cargo.toml");
        fs::write(proj_a.join("target/out.bin"), vec![0_u8; 2048]).expect("out.bin");

        let proj_b = tmp.join("proj-b");
        fs::create_dir_all(proj_b.join("target")).expect("create protected target");
        fs::write(proj_b.join("Cargo.toml"), b"[package]\nname = \"b\"\n").expect("Cargo.toml");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist {
                paths: vec![proj_b.display().to_string()],
            },
            rules: Vec::new(),
        };
        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());

        let res = engine
            .scan_rust_targets(&tmp, 0)
            .expect("rust targets scan should succeed");
        assert_eq!(res.matched_paths, vec![proj_a.join("target")]);
        assert_eq!(res.skipped_whitelisted, vec![proj_b.join("target")]);
        assert!(res.reclaimable_bytes >= 2048);

        let _ = fs::remove_dir_all(&tmp);
    }
}
