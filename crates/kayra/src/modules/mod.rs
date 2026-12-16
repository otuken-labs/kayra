pub mod backup;
pub mod clean;
pub mod doctor;
pub mod setup;
pub mod update;

use otuken_core::model::{CheckStatus, ModuleReport};

/// Print a [`ModuleReport`] in either JSON or concise human-readable format.
pub fn render_report(report: &ModuleReport, json: bool) -> anyhow::Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(report)?);
        return Ok(());
    }

    println!(
        "kayra {} ({} / {}, dry_run={})",
        report.module,
        report.platform.os.as_str(),
        report.platform.arch,
        report.dry_run
    );
    for item in &report.items {
        let icon = match item.status {
            CheckStatus::Ok => "✓",
            CheckStatus::Warn => "!",
            CheckStatus::Error => "✗",
            CheckStatus::Skipped => "•",
        };
        println!("  {icon} [{}] {}: {}", item.id, item.label, item.message);
        if let Some(fix) = &item.remediation {
            println!("      fix: {fix}");
        }
    }
    Ok(())
}
