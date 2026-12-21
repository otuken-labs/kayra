use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use otuken_core::catalog::{load_dock_layout, load_tweaks};
use otuken_core::history::{HistoryEntry, append_entry, default_history_path, utc_timestamp_now};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};
use otuken_core::tweaks::{
    apply_tweaks, current_backend, default_state_dir, evaluate_tweaks, filter_rules, list_backups,
    revert_tweaks,
};

use super::render_report;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TweaksMode {
    Diff,
    List,
    ListBackups,
    Apply,
    Revert(PathBuf),
    Dock { layout: PathBuf, apply: bool },
}

#[derive(Debug, Clone)]
pub struct TweaksOptions {
    pub mode: TweaksMode,
    pub only: Option<String>,
    pub skip: Option<String>,
    pub catalog_path: Option<PathBuf>,
    pub json: bool,
}

/// Build a read-only diff [`ModuleReport`] comparing current OS settings against `tweaks.yaml`.
pub fn build_report(
    platform: &PlatformInfo,
    only: Option<&str>,
    skip: Option<&str>,
    catalog_path: Option<&Path>,
) -> Result<ModuleReport> {
    let catalog = load_tweaks(catalog_path)?;
    let rules = filter_rules(&catalog, platform.os, only, skip)?;
    let backend = current_backend();
    let items = evaluate_tweaks(backend.as_ref(), &rules);

    Ok(ModuleReport {
        module: "tweaks".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    })
}

fn dock_app_dict(app_path: &str) -> String {
    let escaped = app_path.replace('\'', "''");
    format!(
        "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>{escaped}</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>"
    )
}

const DOCK_SPACER_DICT: &str = "<dict><key>tile-data</key><dict/><key>tile-type</key><string>small-spacer-tile</string></dict>";

fn run_dock(platform: &PlatformInfo, layout_path: &Path, apply: bool, json: bool) -> Result<()> {
    if platform.os != PlatformKind::MacOs {
        bail!("--dock layout management is only supported on macOS");
    }

    let layout = load_dock_layout(layout_path)?;
    let mut items = Vec::new();
    let mut plist_entries = Vec::new();

    for (idx, section) in layout.sections.iter().enumerate() {
        let mut added_in_section = 0_usize;
        for app in &section.apps {
            let exists = Path::new(app).exists();
            if exists {
                plist_entries.push(dock_app_dict(app));
                added_in_section += 1;
                items.push(DiagnosticItem {
                    id: format!("dock:{}:{}", section.name, added_in_section),
                    label: format!("[{}] {app}", section.name),
                    status: CheckStatus::Ok,
                    message: if apply {
                        "queued for Dock".into()
                    } else {
                        "app found (dry-run)".into()
                    },
                    remediation: None,
                });
            } else {
                items.push(DiagnosticItem {
                    id: format!("dock:missing:{app}"),
                    label: format!("[{}] {app}", section.name),
                    status: CheckStatus::Warn,
                    message: "application bundle not found (skipped)".into(),
                    remediation: None,
                });
            }
        }
        if layout.add_spacers && added_in_section > 0 && idx + 1 < layout.sections.len() {
            plist_entries.push(DOCK_SPACER_DICT.to_string());
        }
    }

    if apply {
        let state_dir = default_state_dir();
        fs::create_dir_all(&state_dir)?;
        let ts = utc_timestamp_now().replace([':', '-'], "");
        let backup_plist = state_dir.join(format!("dock-backup-{ts}.plist"));

        let export = Command::new("defaults")
            .args(["export", "com.apple.dock"])
            .arg(&backup_plist)
            .status()
            .context("failed to export com.apple.dock backup")?;
        if !export.success() {
            bail!("`defaults export com.apple.dock` exited with {export}");
        }

        let mut cmd = Command::new("defaults");
        cmd.args(["write", "com.apple.dock", "persistent-apps", "-array"]);
        for entry in &plist_entries {
            cmd.arg(entry);
        }
        let status = cmd
            .status()
            .context("failed to write com.apple.dock persistent-apps")?;
        if !status.success() {
            bail!("`defaults write com.apple.dock persistent-apps` exited with {status}");
        }
        let _ = Command::new("killall").arg("Dock").output();

        items.push(DiagnosticItem {
            id: "dock-backup".into(),
            label: "Dock Backup".into(),
            status: CheckStatus::Ok,
            message: format!("saved {}", backup_plist.display()),
            remediation: Some(format!(
                "defaults import com.apple.dock {} && killall Dock",
                backup_plist.display()
            )),
        });

        let entry = HistoryEntry::now(
            "tweaks:dock",
            "ok",
            format!(
                "entries={}, backup={}",
                plist_entries.len(),
                backup_plist.display()
            ),
        );
        let _ = append_entry(&default_history_path(), &entry);
    }

    let report = ModuleReport {
        module: "tweaks:dock".into(),
        dry_run: !apply,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)
}

fn run_list_backups(platform: &PlatformInfo, json: bool) -> Result<()> {
    let state_dir = default_state_dir();
    let backups = list_backups(&state_dir)?;
    let items = if backups.is_empty() {
        vec![DiagnosticItem {
            id: "tweaks-backups".into(),
            label: "Tweak Backups".into(),
            status: CheckStatus::Skipped,
            message: format!("no backups found in {}", state_dir.display()),
            remediation: Some("run `kayra tweaks --apply` to create a backup".into()),
        }]
    } else {
        backups
            .into_iter()
            .map(|path| DiagnosticItem {
                id: path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("backup")
                    .to_string(),
                label: "Backup".into(),
                status: CheckStatus::Ok,
                message: path.display().to_string(),
                remediation: Some(format!("kayra tweaks --revert {}", path.display())),
            })
            .collect()
    };
    let report = ModuleReport {
        module: "tweaks:backups".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)
}

fn run_revert(platform: &PlatformInfo, backup_path: &Path, json: bool) -> Result<()> {
    let backend = current_backend();
    let outcome = revert_tweaks(backend.as_ref(), backup_path)?;
    let history_status = if outcome.failed_count == 0 {
        "ok"
    } else {
        "partial_failure"
    };
    let entry = HistoryEntry::now(
        "tweaks:revert",
        history_status,
        format!(
            "restored={}, failed={}, backup={}",
            outcome.restored_count,
            outcome.failed_count,
            backup_path.display()
        ),
    );
    let _ = append_entry(&default_history_path(), &entry);

    let report = ModuleReport {
        module: "tweaks:revert".into(),
        dry_run: false,
        platform: platform.clone(),
        items: outcome.items,
    };
    render_report(&report, json)?;
    if outcome.failed_count > 0 {
        bail!("{} tweak(s) failed to revert", outcome.failed_count);
    }
    Ok(())
}

pub fn run(platform: &PlatformInfo, opts: &TweaksOptions) -> Result<()> {
    match opts.mode {
        TweaksMode::ListBackups => return run_list_backups(platform, opts.json),
        TweaksMode::Revert(ref backup_path) => return run_revert(platform, backup_path, opts.json),
        TweaksMode::Dock { ref layout, apply } => {
            return run_dock(platform, layout, apply, opts.json);
        }
        TweaksMode::List | TweaksMode::Diff | TweaksMode::Apply => {}
    }

    let catalog = load_tweaks(opts.catalog_path.as_deref())?;
    let rules = filter_rules(
        &catalog,
        platform.os,
        opts.only.as_deref(),
        opts.skip.as_deref(),
    )?;

    if opts.mode == TweaksMode::List {
        let items = rules
            .into_iter()
            .map(|r| DiagnosticItem {
                id: r.id.clone(),
                label: format!("[{}] {}", r.category, r.name),
                status: CheckStatus::Ok,
                message: format!("{} ({} {} = {})", r.description, r.domain, r.key, r.value),
                remediation: None,
            })
            .collect();
        let report = ModuleReport {
            module: "tweaks:list".into(),
            dry_run: true,
            platform: platform.clone(),
            items,
        };
        return render_report(&report, opts.json);
    }

    let backend = current_backend();
    if opts.mode == TweaksMode::Diff {
        let report = ModuleReport {
            module: "tweaks".into(),
            dry_run: true,
            platform: platform.clone(),
            items: evaluate_tweaks(backend.as_ref(), &rules),
        };
        return render_report(&report, opts.json);
    }

    let state_dir = default_state_dir();
    let mut outcome = apply_tweaks(backend.as_ref(), &rules, &state_dir)?;
    if let Some(backup_path) = &outcome.backup_path {
        outcome.items.push(DiagnosticItem {
            id: "tweaks-backup".into(),
            label: "Backup Created".into(),
            status: CheckStatus::Ok,
            message: backup_path.display().to_string(),
            remediation: Some(format!("kayra tweaks --revert {}", backup_path.display())),
        });
    }

    let history_status = if outcome.failed_count == 0 {
        "ok"
    } else {
        "partial_failure"
    };
    let entry = HistoryEntry::now(
        "tweaks",
        history_status,
        format!(
            "applied={}, failed={}",
            outcome.applied_count, outcome.failed_count
        ),
    );
    let _ = append_entry(&default_history_path(), &entry);

    let report = ModuleReport {
        module: "tweaks".into(),
        dry_run: false,
        platform: platform.clone(),
        items: outcome.items,
    };
    render_report(&report, opts.json)?;

    if outcome.failed_count > 0 {
        bail!("{} tweak(s) failed to apply", outcome.failed_count);
    }
    Ok(())
}
