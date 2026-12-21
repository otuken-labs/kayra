use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};
use otuken_alaz::{AlazEngine, CleanProfile, PurgeOptions};
use otuken_core::catalog::load_clean_rules;
use otuken_core::fs_utils::format_bytes;
use otuken_core::history::{HistoryEntry, append_entry, default_history_path};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};

#[derive(Debug, Clone)]
pub struct CleanOptions {
    pub profile: CleanProfile,
    pub rules_path: Option<PathBuf>,
    pub only: Option<String>,
    pub skip: Option<String>,
    pub backup_to: Option<PathBuf>,
    pub rust_targets: Option<PathBuf>,
    pub min_age_days: u64,
    pub containers: bool,
    pub dry_run: bool,
    pub json: bool,
}

/// Build a read-only [`ModuleReport`] summarizing reclaimable caches via the Alaz engine.
pub fn scan_report(
    platform: &PlatformInfo,
    profile: CleanProfile,
    rules_path: Option<&Path>,
) -> Result<ModuleReport> {
    let catalog = load_clean_rules(rules_path)?;
    let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
    let summary = engine.scan(profile);

    let mut items: Vec<DiagnosticItem> = summary
        .rules
        .iter()
        .map(|rule| {
            let status = if rule.reclaimable_bytes > 0 {
                CheckStatus::Warn
            } else {
                CheckStatus::Ok
            };
            let mut msg = format!(
                "{:?} risk — {}",
                rule.risk,
                format_bytes(rule.reclaimable_bytes)
            );
            if !rule.kept_paths.is_empty() {
                let _ = write!(msg, " (keeping {} newest)", rule.kept_paths.len());
            }
            if !rule.skipped_whitelisted.is_empty() {
                let _ = write!(
                    msg,
                    " ({} protected by whitelist)",
                    rule.skipped_whitelisted.len()
                );
            }
            DiagnosticItem {
                id: rule.id.clone(),
                label: rule.name.clone(),
                status,
                message: msg,
                remediation: if rule.reclaimable_bytes > 0 {
                    Some(
                        format!(
                            "kayra clean --profile {:?} --only {} --apply",
                            profile, rule.id
                        )
                        .to_ascii_lowercase(),
                    )
                } else {
                    None
                },
            }
        })
        .collect();

    items.push(DiagnosticItem {
        id: "clean-total".into(),
        label: "Total Reclaimable".into(),
        status: if summary.total_reclaimable_bytes > 0 {
            CheckStatus::Warn
        } else {
            CheckStatus::Ok
        },
        message: format_bytes(summary.total_reclaimable_bytes),
        remediation: Some("kayra clean --profile safe --apply".into()),
    });

    Ok(ModuleReport {
        module: "clean".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    })
}

fn run_container_cleanup(dry_run: bool) -> Vec<DiagnosticItem> {
    let mut items = Vec::new();
    for runtime in ["podman", "docker"] {
        if which::which(runtime).is_err() {
            continue;
        }
        if dry_run {
            let out = Command::new(runtime).args(["system", "df"]).output();
            match out {
                Ok(o) if o.status.success() => {
                    let preview = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .skip(1)
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" | ");
                    items.push(DiagnosticItem {
                        id: format!("container:{runtime}"),
                        label: format!("Container Cache ({runtime})"),
                        status: CheckStatus::Warn,
                        message: if preview.is_empty() {
                            "ready to prune dangling images & build cache (volumes preserved)"
                                .into()
                        } else {
                            preview
                        },
                        remediation: Some(format!("{runtime} system prune -f (volumes preserved)")),
                    });
                }
                Ok(o) => {
                    let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    items.push(DiagnosticItem {
                        id: format!("container:{runtime}"),
                        label: format!("Container Cache ({runtime})"),
                        status: CheckStatus::Skipped,
                        message: if stderr.is_empty() {
                            format!("{runtime} daemon not running")
                        } else {
                            stderr
                        },
                        remediation: None,
                    });
                }
                Err(err) => items.push(DiagnosticItem {
                    id: format!("container:{runtime}"),
                    label: format!("Container Cache ({runtime})"),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: None,
                }),
            }
        } else {
            // Safety invariant: NEVER pass `--volumes` to protect local DB volumes.
            let out = Command::new(runtime)
                .args(["system", "prune", "-f"])
                .output();
            match out {
                Ok(o) if o.status.success() => items.push(DiagnosticItem {
                    id: format!("container:{runtime}"),
                    label: format!("Container Cache ({runtime})"),
                    status: CheckStatus::Ok,
                    message: "pruned dangling images & build cache (volumes preserved)".into(),
                    remediation: None,
                }),
                Ok(o) => {
                    let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    items.push(DiagnosticItem {
                        id: format!("container:{runtime}"),
                        label: format!("Container Cache ({runtime})"),
                        status: CheckStatus::Error,
                        message: if stderr.is_empty() {
                            format!("`{runtime} system prune -f` exited with {}", o.status)
                        } else {
                            stderr
                        },
                        remediation: None,
                    });
                }
                Err(err) => items.push(DiagnosticItem {
                    id: format!("container:{runtime}"),
                    label: format!("Container Cache ({runtime})"),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: None,
                }),
            }
        }
    }

    if items.is_empty() {
        items.push(DiagnosticItem {
            id: "containers".into(),
            label: "Container Runtimes".into(),
            status: CheckStatus::Skipped,
            message: "neither 'podman' nor 'docker' found on PATH".into(),
            remediation: None,
        });
    }
    items
}

pub fn run(opts: &CleanOptions) -> Result<()> {
    let catalog = load_clean_rules(opts.rules_path.as_deref())?;
    let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());

    let mut summary = engine.purge_with_options(
        opts.profile,
        &PurgeOptions {
            dry_run: opts.dry_run,
            only: opts.only.clone(),
            skip: opts.skip.clone(),
            backup_to: opts.backup_to.clone(),
        },
    )?;

    if let Some(root) = opts.rust_targets.as_deref() {
        let rust_rule = engine.scan_rust_targets(root, opts.min_age_days)?;
        summary.total_reclaimable_bytes = summary
            .total_reclaimable_bytes
            .saturating_add(rust_rule.reclaimable_bytes);
        if !opts.dry_run && !rust_rule.matched_paths.is_empty() {
            let (removed, backup_dir) = engine.execute_removals(
                opts.profile,
                std::slice::from_ref(&rust_rule),
                opts.backup_to.as_deref(),
            )?;
            summary.total_removed_bytes = summary.total_removed_bytes.saturating_add(removed);
            if summary.backup_dir.is_none() {
                summary.backup_dir = backup_dir;
            }
        }
        summary.rules.push(rust_rule);
    }

    let container_items = if opts.containers {
        run_container_cleanup(opts.dry_run)
    } else {
        Vec::new()
    };

    if !opts.dry_run {
        let entry = HistoryEntry::now(
            format!("clean:{:?}", opts.profile).to_ascii_lowercase(),
            "ok",
            format!(
                "removed={}, reclaimable={}",
                format_bytes(summary.total_removed_bytes),
                format_bytes(summary.total_reclaimable_bytes)
            ),
        );
        let _ = append_entry(&default_history_path(), &entry);
    }

    if opts.json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
        return Ok(());
    }

    println!(
        "kayra clean (engine=alaz, profile={:?}, dry_run={})",
        summary.profile, summary.dry_run
    );
    for rule in &summary.rules {
        let size = format_bytes(rule.reclaimable_bytes);
        println!(
            "  • [{}] {} ({:?}) — {}",
            rule.id, rule.name, rule.risk, size
        );
        if !rule.kept_paths.is_empty() {
            println!("      preserved newest: {}", rule.kept_paths.len());
        }
        if !rule.skipped_whitelisted.is_empty() {
            println!(
                "      protected by whitelist: {}",
                rule.skipped_whitelisted.len()
            );
        }
    }
    for item in &container_items {
        println!("  • [{}] {}: {}", item.id, item.label, item.message);
    }
    if let Some(backup_dir) = &summary.backup_dir {
        println!("Backup archived to: {}", backup_dir.display());
    }
    println!(
        "Total reclaimable: {} | Removed: {}",
        format_bytes(summary.total_reclaimable_bytes),
        format_bytes(summary.total_removed_bytes)
    );

    if container_items
        .iter()
        .any(|i| i.status == CheckStatus::Error)
    {
        bail!("one or more container cleanup commands failed");
    }
    Ok(())
}
