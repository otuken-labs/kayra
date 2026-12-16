//! Alaz: Declarative, whitelist-protected developer disk cleanup engine.
//!
//! Enforces three non-negotiable safety invariants:
//! 1. Hard-whitelisted paths are never modified or deleted.
//! 2. Rules are filtered by target platform and maximum risk profile.
//! 3. Dry-run is the default mode; destructive actions require explicit opt-in.

use std::path::{Path, PathBuf};

use anyhow::Result;
use otuken_core::fs_utils::{expand_tilde, path_size_bytes};
use otuken_core::model::{CleanCatalog, CleanRule, PlatformKind, RiskLevel};
use serde::{Deserialize, Serialize};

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

/// Scan result for a single cleanup rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleScanResult {
    pub id: String,
    pub category: String,
    pub name: String,
    pub risk: RiskLevel,
    pub auto_rebuild: bool,
    pub matched_paths: Vec<PathBuf>,
    pub skipped_whitelisted: Vec<PathBuf>,
    pub reclaimable_bytes: u64,
}

/// Aggregate result of an Alaz scan or purge pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanSummary {
    pub profile: CleanProfile,
    pub dry_run: bool,
    pub total_reclaimable_bytes: u64,
    pub total_removed_bytes: u64,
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
        let max_risk = profile.max_risk();
        let mut results = Vec::new();
        let mut total_reclaimable = 0_u64;

        for rule in &self.rules {
            if !rule.platforms.is_empty() && !rule.platforms.contains(&self.platform) {
                continue;
            }
            if rule.risk > max_risk {
                continue;
            }

            let mut matched_paths = Vec::new();
            let mut skipped_whitelisted = Vec::new();
            let mut rule_bytes = 0_u64;

            for raw in &rule.paths {
                let expanded = expand_tilde(raw);
                if self.is_whitelisted(&expanded) {
                    skipped_whitelisted.push(expanded);
                    continue;
                }
                if expanded.exists() {
                    rule_bytes = rule_bytes.saturating_add(path_size_bytes(&expanded));
                    matched_paths.push(expanded);
                }
            }

            total_reclaimable = total_reclaimable.saturating_add(rule_bytes);
            results.push(RuleScanResult {
                id: rule.id.clone(),
                category: rule.category.clone(),
                name: rule.name.clone(),
                risk: rule.risk,
                auto_rebuild: rule.auto_rebuild,
                matched_paths,
                skipped_whitelisted,
                reclaimable_bytes: rule_bytes,
            });
        }

        CleanSummary {
            profile,
            dry_run: true,
            total_reclaimable_bytes: total_reclaimable,
            total_removed_bytes: 0,
            rules: results,
        }
    }

    /// Purge matched paths for `profile`. When `dry_run` is `true`, no files are deleted.
    pub fn purge(&self, profile: CleanProfile, dry_run: bool) -> Result<CleanSummary> {
        let mut summary = self.scan(profile);
        summary.dry_run = dry_run;
        if dry_run {
            return Ok(summary);
        }

        let mut removed = 0_u64;
        for rule in &summary.rules {
            for path in &rule.matched_paths {
                if self.is_whitelisted(path) || !path.exists() {
                    continue;
                }
                let size = path_size_bytes(path);
                if path.is_dir() {
                    std::fs::remove_dir_all(path)?;
                } else {
                    std::fs::remove_file(path)?;
                }
                removed = removed.saturating_add(size);
            }
        }
        summary.total_removed_bytes = removed;
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use otuken_core::model::CleanWhitelist;

    use super::*;

    #[test]
    fn hard_whitelist_blocks_protected_paths_even_on_purge() {
        let tmp = std::env::temp_dir().join("otuken-alaz-whitelist-test");
        let protected = tmp.join("protected-cache");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&protected).expect("create protected dir");
        std::fs::write(protected.join("keep.txt"), b"important").expect("write file");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist {
                paths: vec![protected.display().to_string()],
            },
            rules: vec![CleanRule {
                id: "test-rule".into(),
                category: "test".into(),
                name: "Test Rule".into(),
                description: "Attempts to target a whitelisted directory".into(),
                platforms: vec![PlatformKind::current()],
                paths: vec![protected.display().to_string()],
                risk: RiskLevel::Zero,
                auto_rebuild: true,
            }],
        };

        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
        let result = engine
            .purge(CleanProfile::Safe, false)
            .expect("purge should complete safely");

        assert!(protected.join("keep.txt").exists());
        assert_eq!(result.total_removed_bytes, 0);
        assert_eq!(result.rules[0].skipped_whitelisted.len(), 1);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn dry_run_never_deletes_matched_files() {
        let tmp = std::env::temp_dir().join("otuken-alaz-dryrun-test");
        let cache = tmp.join("build-cache");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&cache).expect("create cache dir");
        std::fs::write(cache.join("artifact.bin"), vec![0_u8; 4096]).expect("write artifact");

        let catalog = CleanCatalog {
            whitelist: CleanWhitelist::default(),
            rules: vec![CleanRule {
                id: "cache-rule".into(),
                category: "test".into(),
                name: "Build Cache".into(),
                description: "Safe cache".into(),
                platforms: vec![PlatformKind::current()],
                paths: vec![cache.display().to_string()],
                risk: RiskLevel::Zero,
                auto_rebuild: true,
            }],
        };

        let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
        let summary = engine
            .purge(CleanProfile::Safe, true)
            .expect("dry-run should succeed");

        assert!(summary.dry_run);
        assert_eq!(summary.total_removed_bytes, 0);
        assert!(summary.total_reclaimable_bytes >= 4096);
        assert!(cache.join("artifact.bin").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
