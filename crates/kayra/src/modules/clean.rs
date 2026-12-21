use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use otuken_alaz::{AlazEngine, CleanProfile};
use otuken_core::catalog::load_clean_rules;
use otuken_core::fs_utils::format_bytes;
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};

/// Build a read-only [`ModuleReport`] summarizing reclaimable caches via the Alaz engine.
pub fn scan_report(
    platform: &PlatformInfo,
    profile: CleanProfile,
    rules_path: Option<&Path>,
) -> Result<ModuleReport> {
    let catalog = load_clean_rules(rules_path)?;
    let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
    let summary = engine.purge(profile, true)?;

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
                remediation: None,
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

pub fn run(
    profile: CleanProfile,
    rules_path: Option<&Path>,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    let catalog = load_clean_rules(rules_path)?;
    let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
    let summary = engine.purge(profile, dry_run)?;

    if json {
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
        if !rule.skipped_whitelisted.is_empty() {
            println!(
                "      protected by whitelist: {}",
                rule.skipped_whitelisted.len()
            );
        }
    }
    println!(
        "Total reclaimable: {} | Removed: {}",
        format_bytes(summary.total_reclaimable_bytes),
        format_bytes(summary.total_removed_bytes)
    );
    Ok(())
}
