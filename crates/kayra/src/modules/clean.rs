use std::path::Path;

use anyhow::Result;
use otuken_alaz::{AlazEngine, CleanProfile};
use otuken_core::catalog::load_clean_rules;
use otuken_core::fs_utils::format_bytes;
use otuken_core::model::PlatformKind;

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
