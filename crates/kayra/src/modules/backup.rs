use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};
use otuken_core::backup::{create_snapshot, verify_snapshot};
use otuken_core::fs_utils::{expand_tilde, format_bytes, path_size_bytes};
use otuken_core::history::{HistoryEntry, append_entry, default_history_path};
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
        if path.symlink_metadata().is_ok() {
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

fn collect_toolchain_inventories() -> Vec<(&'static str, String)> {
    let specs: [(&str, &str, &[&str]); 4] = [
        (
            "inventory/brew-formulae.txt",
            "brew",
            &["list", "--formula", "-1"],
        ),
        (
            "inventory/brew-casks.txt",
            "brew",
            &["list", "--cask", "-1"],
        ),
        ("inventory/mise-ls.txt", "mise", &["ls", "--installed"]),
        (
            "inventory/pnpm-global.txt",
            "pnpm",
            &["list", "-g", "--depth=0"],
        ),
    ];

    let mut out = Vec::new();
    for (rel, bin, args) in specs {
        if which::which(bin).is_err() {
            continue;
        }
        if let Ok(output) = Command::new(bin).args(args).output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            if !text.trim().is_empty() {
                out.push((rel, text));
            }
        }
    }
    out
}

fn run_verify(platform: &PlatformInfo, snapshot_dir: &Path, json: bool) -> Result<()> {
    let res = verify_snapshot(snapshot_dir)?;
    let mut items = vec![DiagnosticItem {
        id: "sha256sums".into(),
        label: "SHA-256 Checksum Verification".into(),
        status: if res.is_ok() {
            CheckStatus::Ok
        } else {
            CheckStatus::Error
        },
        message: format!(
            "{} verified, {} missing, {} mismatched",
            res.verified_count,
            res.missing.len(),
            res.mismatched.len()
        ),
        remediation: None,
    }];
    for path in &res.missing {
        items.push(DiagnosticItem {
            id: format!("missing:{path}"),
            label: "Missing File".into(),
            status: CheckStatus::Error,
            message: path.clone(),
            remediation: None,
        });
    }
    for path in &res.mismatched {
        items.push(DiagnosticItem {
            id: format!("mismatch:{path}"),
            label: "Checksum Mismatch".into(),
            status: CheckStatus::Error,
            message: path.clone(),
            remediation: None,
        });
    }

    let report = ModuleReport {
        module: "backup:verify".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)?;
    if !res.is_ok() {
        bail!(
            "snapshot verification failed ({} missing, {} mismatched)",
            res.missing.len(),
            res.mismatched.len()
        );
    }
    Ok(())
}

pub fn run(
    platform: &PlatformInfo,
    output: Option<&Path>,
    verify: Option<&Path>,
    include_ssh: bool,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    if let Some(snapshot_dir) = verify {
        return run_verify(platform, snapshot_dir, json);
    }

    if dry_run {
        let report = build_report(platform, output, include_ssh, true);
        return render_report(&report, json);
    }

    let Some(output_root) = output else {
        let report = build_report(platform, None, include_ssh, false);
        render_report(&report, json)?;
        bail!("--apply requires --output <directory>");
    };

    let mut targets: Vec<(String, PathBuf)> = DEFAULT_BACKUP_TARGETS
        .iter()
        .map(|raw| ((*raw).to_string(), expand_tilde(raw)))
        .collect();
    if include_ssh {
        targets.push(("~/.ssh".into(), expand_tilde("~/.ssh")));
    }

    let inventories = collect_toolchain_inventories();
    let snap = create_snapshot(&targets, output_root, &inventories)?;

    let entry = HistoryEntry::now(
        "backup",
        "ok",
        format!(
            "files={}, symlinks={}, size={}, dir={}",
            snap.files_copied,
            snap.symlinks_recorded,
            format_bytes(snap.total_bytes),
            snap.snapshot_dir.display()
        ),
    );
    let _ = append_entry(&default_history_path(), &entry);

    let mut items = vec![
        DiagnosticItem {
            id: "backup-snapshot".into(),
            label: "Snapshot Created".into(),
            status: CheckStatus::Ok,
            message: format!(
                "{} ({} files, {} symlinks, {})",
                snap.snapshot_dir.display(),
                snap.files_copied,
                snap.symlinks_recorded,
                format_bytes(snap.total_bytes)
            ),
            remediation: Some(format!(
                "kayra backup --verify {}",
                snap.snapshot_dir.display()
            )),
        },
        DiagnosticItem {
            id: "backup-sha256sums".into(),
            label: "SHA256SUMS & symlinks.json".into(),
            status: CheckStatus::Ok,
            message: format!(
                "{} checksums written, {} symlinks recorded",
                snap.checksums_written, snap.symlinks_recorded
            ),
            remediation: None,
        },
    ];
    if include_ssh {
        items.push(DiagnosticItem {
            id: "backup-ssh-reminder".into(),
            label: "SSH Keys Included".into(),
            status: CheckStatus::Warn,
            message: "store this snapshot on an encrypted volume or archive".into(),
            remediation: None,
        });
    }

    let report = ModuleReport {
        module: "backup".into(),
        dry_run: false,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)
}
