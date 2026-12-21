pub mod backup;
pub mod clean;
pub mod doctor;
pub mod self_update;
pub mod setup;
pub mod tweaks;
pub mod update;

use std::io::{self, Write};

use anyhow::Result;
use otuken_core::model::{CheckStatus, ModuleReport};

/// Print a [`ModuleReport`] in either JSON or concise human-readable format.
pub fn render_report(report: &ModuleReport, json: bool) -> Result<()> {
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

/// Prompt the user for a `[y/N]` confirmation on stdin.
pub fn prompt_confirm(prompt: &str) -> Result<bool> {
    print!("{prompt} [y/N] ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let answer = input.trim().to_ascii_lowercase();
    Ok(matches!(answer.as_str(), "y" | "yes"))
}
