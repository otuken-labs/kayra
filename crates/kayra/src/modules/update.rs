use anyhow::Result;
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};
use tokio::process::Command;

use super::render_report;

async fn check_tool(id: &str, label: &str, bin: &str, args: &[&str]) -> DiagnosticItem {
    if which::which(bin).is_err() {
        return DiagnosticItem {
            id: id.into(),
            label: label.into(),
            status: CheckStatus::Skipped,
            message: format!("'{bin}' not found on PATH"),
            remediation: None,
        };
    }

    match Command::new(bin).args(args).output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if stdout.is_empty() {
                DiagnosticItem {
                    id: id.into(),
                    label: label.into(),
                    status: CheckStatus::Ok,
                    message: "up to date".into(),
                    remediation: None,
                }
            } else {
                let count = stdout.lines().count();
                DiagnosticItem {
                    id: id.into(),
                    label: label.into(),
                    status: CheckStatus::Warn,
                    message: format!("{count} update(s) available"),
                    remediation: Some(format!("run {bin} upgrade")),
                }
            }
        }
        Err(e) => DiagnosticItem {
            id: id.into(),
            label: label.into(),
            status: CheckStatus::Error,
            message: format!("failed to run '{bin}': {e}"),
            remediation: None,
        },
    }
}

pub async fn run(platform: &PlatformInfo, dry_run: bool, json: bool) -> Result<()> {
    let (brew_formulae, brew_casks, mise_tools, pnpm_globals) = tokio::join!(
        check_tool(
            "brew-formulae",
            "Homebrew Formulae",
            "brew",
            &["outdated", "--formula", "--quiet"]
        ),
        check_tool(
            "brew-casks",
            "Homebrew Casks",
            "brew",
            &["outdated", "--cask", "--quiet"]
        ),
        check_tool("mise", "mise Runtimes", "mise", &["outdated"]),
        check_tool(
            "pnpm-global",
            "pnpm Global Packages",
            "pnpm",
            &["outdated", "-g"]
        ),
    );

    let report = ModuleReport {
        module: "update".into(),
        dry_run,
        platform: platform.clone(),
        items: vec![brew_formulae, brew_casks, mise_tools, pnpm_globals],
    };
    render_report(&report, json)
}
