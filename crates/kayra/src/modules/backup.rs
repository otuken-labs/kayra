use std::path::Path;

use anyhow::Result;
use otuken_core::fs_utils::{expand_tilde, format_bytes, path_size_bytes};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};

use super::render_report;

const DEFAULT_BACKUP_TARGETS: [&str; 6] = [
    "~/.zshrc",
    "~/.zprofile",
    "~/.gitconfig",
    "~/.config/ghostty",
    "~/.config/mise",
    "~/.config/zed",
];

/// Inspect backup targets and return a standardized [`ModuleReport`].
#[must_use]
pub fn build_report(
    platform: &PlatformInfo,
    output: Option<&Path>,
    include_ssh: bool,
    dry_run: bool,
) -> ModuleReport {
    let mut targets: Vec<&str> = DEFAULT_BACKUP_TARGETS.to_vec();
    if include_ssh {
        targets.push("~/.ssh");
    }

    let mut items = Vec::new();
    for raw in targets {
        let path = expand_tilde(raw);
        if path.exists() {
            let size = path_size_bytes(&path);
            items.push(DiagnosticItem {
                id: raw.to_string(),
                label: raw.to_string(),
                status: CheckStatus::Ok,
                message: format!("ready ({})", format_bytes(size)),
                remediation: None,
            });
        } else {
            items.push(DiagnosticItem {
                id: raw.to_string(),
                label: raw.to_string(),
                status: CheckStatus::Skipped,
                message: "not present on host".into(),
                remediation: None,
            });
        }
    }

    if !dry_run && output.is_none() {
        items.push(DiagnosticItem {
            id: "backup-destination".into(),
            label: "Destination Directory".into(),
            status: CheckStatus::Error,
            message: "--apply requires --output <directory>".into(),
            remediation: Some("pass --output /path/to/encrypted-backup-dir".into()),
        });
    }

    ModuleReport {
        module: "backup".into(),
        dry_run,
        platform: platform.clone(),
        items,
    }
}

pub fn run(
    platform: &PlatformInfo,
    output: Option<&Path>,
    include_ssh: bool,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    let report = build_report(platform, output, include_ssh, dry_run);
    render_report(&report, json)
}
