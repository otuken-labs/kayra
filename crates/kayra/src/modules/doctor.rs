use std::path::Path;

use anyhow::Result;
use otuken_core::fs_utils::expand_tilde;
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};

use super::render_report;

/// Run environment health checks and return a standardized [`ModuleReport`].
#[must_use]
pub fn build_report(platform: &PlatformInfo, fix: bool) -> ModuleReport {
    let mut items = Vec::new();

    // 1. Core CLI toolchain presence
    for (id, bin) in [
        ("tool-git", "git"),
        ("tool-mise", "mise"),
        ("tool-code", "code"),
    ] {
        let (status, message) = match which::which(bin) {
            Ok(path) => (CheckStatus::Ok, path.display().to_string()),
            Err(_) => (CheckStatus::Skipped, format!("'{bin}' not found on PATH")),
        };
        items.push(DiagnosticItem {
            id: id.into(),
            label: format!("CLI: {bin}"),
            status,
            message,
            remediation: None,
        });
    }

    // 2. macOS-specific checks (Xcode/GUI shims & Starship cache)
    if platform.os == PlatformKind::MacOs {
        let mut missing_shims = Vec::new();
        for tool in ["node", "npm", "npx", "pnpm", "pod"] {
            let link = Path::new("/opt/homebrew/bin").join(tool);
            if !link.exists() {
                missing_shims.push(tool);
            }
        }
        if missing_shims.is_empty() {
            items.push(DiagnosticItem {
                id: "macos-gui-shims".into(),
                label: "macOS GUI Shim Symlinks".into(),
                status: CheckStatus::Ok,
                message: "all mise shims present in /opt/homebrew/bin".into(),
                remediation: None,
            });
        } else {
            items.push(DiagnosticItem {
                id: "macos-gui-shims".into(),
                label: "macOS GUI Shim Symlinks".into(),
                status: CheckStatus::Warn,
                message: format!("missing shims: {}", missing_shims.join(", ")),
                remediation: Some(
                    "link ~/.local/share/mise/shims/<tool> into /opt/homebrew/bin/<tool>".into(),
                ),
            });
        }

        let starship_cache = expand_tilde("~/.cache/starship/init.zsh");
        if which::which("starship").is_ok() {
            if starship_cache.is_file() {
                items.push(DiagnosticItem {
                    id: "starship-cache".into(),
                    label: "Starship Shell Cache".into(),
                    status: CheckStatus::Ok,
                    message: starship_cache.display().to_string(),
                    remediation: None,
                });
            } else {
                items.push(DiagnosticItem {
                    id: "starship-cache".into(),
                    label: "Starship Shell Cache".into(),
                    status: CheckStatus::Warn,
                    message: "cached init file not found".into(),
                    remediation: Some(
                        "mkdir -p ~/.cache/starship && starship init zsh > ~/.cache/starship/init.zsh"
                            .into(),
                    ),
                });
            }
        }
    }

    ModuleReport {
        module: "doctor".into(),
        dry_run: !fix,
        platform: platform.clone(),
        items,
    }
}

pub fn run(platform: &PlatformInfo, fix: bool, json: bool) -> Result<()> {
    let report = build_report(platform, fix);
    render_report(&report, json)
}
