use std::process::Stdio;

use anyhow::{Result, bail};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};
use otuken_core::self_update::{InstallMethod, check_latest_release, open_release_page};
use tokio::process::Command;

use super::render_report;

#[allow(clippy::too_many_lines)]
pub async fn run(platform: &PlatformInfo, dry_run: bool, json: bool) -> Result<()> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let check = tokio::task::spawn_blocking(move || check_latest_release(&current))
        .await
        .map_err(|e| anyhow::anyhow!("self-update task failed: {e}"))??;

    if !check.update_available {
        let report = ModuleReport {
            module: "self-update".into(),
            dry_run,
            platform: platform.clone(),
            items: vec![DiagnosticItem {
                id: "kayra".into(),
                label: "Kayra".into(),
                status: CheckStatus::Ok,
                message: format!(
                    "already up to date (v{}, method={})",
                    check.current_version,
                    check.install_method.as_str()
                ),
                remediation: None,
            }],
        };
        return render_report(&report, json);
    }

    let fix_hint = match check.install_method {
        InstallMethod::Homebrew => "brew upgrade otuken-labs/tap/kayra".to_string(),
        InstallMethod::Standalone => check.release_url.clone(),
    };

    if dry_run {
        let report = ModuleReport {
            module: "self-update".into(),
            dry_run: true,
            platform: platform.clone(),
            items: vec![DiagnosticItem {
                id: "kayra".into(),
                label: "Kayra".into(),
                status: CheckStatus::Warn,
                message: format!(
                    "v{} -> v{} available (method={})",
                    check.current_version,
                    check.latest_version,
                    check.install_method.as_str()
                ),
                remediation: Some(fix_hint),
            }],
        };
        return render_report(&report, json);
    }

    match check.install_method {
        InstallMethod::Homebrew => {
            if !json {
                println!(
                    "==> Upgrading Kayra v{} -> v{} via Homebrew...",
                    check.current_version, check.latest_version
                );
            }
            let status = Command::new("brew")
                .args(["upgrade", "otuken-labs/tap/kayra"])
                .stdin(Stdio::inherit())
                .stdout(if json {
                    Stdio::null()
                } else {
                    Stdio::inherit()
                })
                .stderr(if json {
                    Stdio::null()
                } else {
                    Stdio::inherit()
                })
                .status()
                .await?;
            if !status.success() {
                bail!("`brew upgrade otuken-labs/tap/kayra` exited with {status}");
            }
            let report = ModuleReport {
                module: "self-update".into(),
                dry_run: false,
                platform: platform.clone(),
                items: vec![DiagnosticItem {
                    id: "kayra".into(),
                    label: "Kayra".into(),
                    status: CheckStatus::Ok,
                    message: format!("upgraded to v{}", check.latest_version),
                    remediation: None,
                }],
            };
            render_report(&report, json)
        }
        InstallMethod::Standalone => {
            if !json {
                let _ = open_release_page(&check.release_url);
            }
            let report = ModuleReport {
                module: "self-update".into(),
                dry_run: false,
                platform: platform.clone(),
                items: vec![DiagnosticItem {
                    id: "kayra".into(),
                    label: "Kayra".into(),
                    status: CheckStatus::Warn,
                    message: format!(
                        "opened release page for v{} ({})",
                        check.latest_version, check.release_url
                    ),
                    remediation: Some(check.release_url),
                }],
            };
            render_report(&report, json)
        }
    }
}
