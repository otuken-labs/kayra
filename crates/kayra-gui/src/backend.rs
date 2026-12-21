use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use otuken_alaz::{AlazEngine, CleanProfile, PurgeOptions};
use otuken_core::backup::{create_snapshot, verify_snapshot};
use otuken_core::catalog::{load_clean_rules, load_presets, load_tweaks};
use otuken_core::fs_utils::{expand_tilde, format_bytes, path_size_bytes};
use otuken_core::history::{HistoryEntry, append_entry, default_history_path, read_recent};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};
use otuken_core::setup::InstalledInventory;
use otuken_core::tweaks::{
    apply_tweaks, current_backend, default_state_dir, evaluate_tweaks, filter_rules, revert_tweaks,
};

use crate::state::{
    ActionKind, BackupMeta, CleanMeta, GuiModule, PackageStatusItem, PendingAction,
    PresetBreakdown, TweaksMeta,
};

const BACKUP_TARGETS: [&str; 6] = [
    "~/.zshrc",
    "~/.zprofile",
    "~/.gitconfig",
    "~/.config/ghostty",
    "~/.config/mise",
    "~/.config/zed",
];

const DEFAULT_BACKUP_ROOT: &str = "~/Backups/kayra";

/// Enriched payload returned by background module loaders.
#[derive(Debug)]
pub enum LoadedModuleData {
    Setup {
        report: ModuleReport,
        breakdowns: BTreeMap<String, PresetBreakdown>,
    },
    Clean {
        report: ModuleReport,
        meta: CleanMeta,
    },
    Backup {
        report: ModuleReport,
        meta: BackupMeta,
    },
    Tweaks {
        report: ModuleReport,
        meta: TweaksMeta,
    },
    Standard(ModuleReport),
}

/// Resolve the `kayra` CLI executable (sibling binary first, then `PATH`).
fn find_kayra_bin() -> Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(if cfg!(windows) { "kayra.exe" } else { "kayra" });
        if sibling.is_file() {
            return Ok(sibling);
        }
    }
    which::which("kayra").context(
        "could not locate `kayra` CLI binary (install via `brew install otuken-labs/tap/kayra` or `cargo build -p kayra`)",
    )
}

fn run_kayra_json(args: &[&str]) -> Result<ModuleReport> {
    let bin = find_kayra_bin()?;
    let output = Command::new(&bin)
        .args(args)
        .arg("--json")
        .output()
        .with_context(|| format!("failed to run `{}`", bin.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        bail!(
            "`kayra {}` exited with {}{}",
            args.join(" "),
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        );
    }
    serde_json::from_slice(&output.stdout).context("failed to parse `kayra --json` output")
}

fn capture_stdout(cmd: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(cmd).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn probe_installed_inventory() -> InstalledInventory {
    let brew_formulae = capture_stdout("brew", &["list", "--formula", "-1"])
        .map(|s| InstalledInventory::parse_brew_list(&s))
        .unwrap_or_default();
    let brew_casks = capture_stdout("brew", &["list", "--cask", "-1"])
        .map(|s| InstalledInventory::parse_brew_list(&s))
        .unwrap_or_default();
    let mise_tools = capture_stdout("mise", &["ls", "--installed"])
        .map(|s| InstalledInventory::parse_mise_ls(&s))
        .unwrap_or_default();
    InstalledInventory {
        brew_formulae,
        brew_casks,
        mise_tools,
    }
}

fn load_setup_data(platform: &PlatformInfo) -> Result<LoadedModuleData> {
    let catalog = load_presets(None)?;
    let inventory = probe_installed_inventory();
    let mut breakdowns = BTreeMap::new();
    let mut items = Vec::new();

    for preset in catalog
        .presets
        .iter()
        .filter(|p| p.platforms.is_empty() || p.platforms.contains(&platform.os))
    {
        let mut packages = Vec::new();
        for f in &preset.brew_formulae {
            packages.push(PackageStatusItem {
                kind: "formula",
                name: f.clone(),
                installed: inventory.has_brew_formula(f),
            });
        }
        for c in &preset.brew_casks {
            packages.push(PackageStatusItem {
                kind: "cask",
                name: c.clone(),
                installed: inventory.has_brew_cask(c),
            });
        }
        for (tool, ver) in &preset.mise_tools {
            packages.push(PackageStatusItem {
                kind: "mise",
                name: format!("{tool}@{ver}"),
                installed: inventory.has_mise_tool(tool, ver),
            });
        }
        let breakdown = PresetBreakdown { packages };
        let missing = breakdown.missing_count();
        let total = breakdown.packages.len();
        let status = if missing == 0 {
            CheckStatus::Ok
        } else {
            CheckStatus::Warn
        };
        let message = if missing == 0 {
            format!("All {total} package(s) installed — {}", preset.description)
        } else {
            format!("{missing} of {total} missing — {}", preset.description)
        };
        breakdowns.insert(preset.id.clone(), breakdown);
        items.push(DiagnosticItem {
            id: preset.id.clone(),
            label: preset.name.clone(),
            status,
            message,
            remediation: (missing > 0)
                .then(|| format!("kayra setup --preset {} --apply", preset.id)),
        });
    }

    Ok(LoadedModuleData::Setup {
        report: ModuleReport {
            module: "setup".into(),
            dry_run: true,
            platform: platform.clone(),
            items,
        },
        breakdowns,
    })
}

fn load_clean_data(platform: &PlatformInfo, profile: CleanProfile) -> Result<LoadedModuleData> {
    let catalog = load_clean_rules(None)?;
    let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
    let summary = engine.scan(profile);
    let mut rule_bytes = BTreeMap::new();
    let mut rule_risks = BTreeMap::new();

    let mut rules_sorted = summary.rules.clone();
    rules_sorted.sort_by_key(|a| std::cmp::Reverse(a.reclaimable_bytes));

    let items: Vec<DiagnosticItem> = rules_sorted
        .iter()
        .map(|rule| {
            rule_bytes.insert(rule.id.clone(), rule.reclaimable_bytes);
            rule_risks.insert(rule.id.clone(), rule.risk);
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
            if !rule.kept_paths.is_empty() {
                let _ = write!(msg, " (keeping {} newest)", rule.kept_paths.len());
            }
            DiagnosticItem {
                id: rule.id.clone(),
                label: rule.name.clone(),
                status,
                message: msg,
                remediation: (rule.reclaimable_bytes > 0).then(|| {
                    format!(
                        "kayra clean --profile {} --only {} --apply",
                        profile_arg(profile),
                        rule.id
                    )
                }),
            }
        })
        .collect();

    Ok(LoadedModuleData::Clean {
        report: ModuleReport {
            module: "clean".into(),
            dry_run: true,
            platform: platform.clone(),
            items,
        },
        meta: CleanMeta {
            profile,
            total_reclaimable_bytes: summary.total_reclaimable_bytes,
            rule_bytes,
            rule_risks,
        },
    })
}

fn list_snapshots(backup_root: &PathBuf) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(backup_root) else {
        return Vec::new();
    };
    let mut snaps: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("kayra-backup-"))
        })
        .collect();
    snaps.sort();
    snaps.reverse();
    snaps
}

fn load_backup_data(platform: &PlatformInfo) -> LoadedModuleData {
    let backup_root = expand_tilde(DEFAULT_BACKUP_ROOT);
    let snapshots = list_snapshots(&backup_root);

    let items = BACKUP_TARGETS
        .iter()
        .map(|raw| {
            let path = expand_tilde(raw);
            if path.symlink_metadata().is_ok() {
                DiagnosticItem {
                    id: (*raw).to_string(),
                    label: (*raw).to_string(),
                    status: CheckStatus::Ok,
                    message: format!("ready ({})", format_bytes(path_size_bytes(&path))),
                    remediation: None,
                }
            } else {
                DiagnosticItem {
                    id: (*raw).to_string(),
                    label: (*raw).to_string(),
                    status: CheckStatus::Skipped,
                    message: "not present on host".into(),
                    remediation: None,
                }
            }
        })
        .collect();

    LoadedModuleData::Backup {
        report: ModuleReport {
            module: "backup".into(),
            dry_run: true,
            platform: platform.clone(),
            items,
        },
        meta: BackupMeta {
            backup_root,
            snapshots,
        },
    }
}

fn find_latest_tweak_backup() -> Option<PathBuf> {
    let state_dir = default_state_dir();
    let entries = fs::read_dir(state_dir).ok()?;
    let mut backups: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("tweaks-backup-"))
                && p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        })
        .collect();
    backups.sort();
    backups.pop()
}

fn load_tweaks_data(platform: &PlatformInfo) -> Result<LoadedModuleData> {
    let catalog = load_tweaks(None)?;
    let rules = filter_rules(&catalog, platform.os, None, None)?;
    let mut categories_set = BTreeSet::new();
    let mut rule_categories = BTreeMap::new();
    for rule in &rules {
        categories_set.insert(rule.category.clone());
        rule_categories.insert(rule.id.clone(), rule.category.clone());
    }
    let backend = current_backend();
    let items = evaluate_tweaks(backend.as_ref(), &rules);
    let has_fda_blocked = items
        .iter()
        .any(|i| i.status == CheckStatus::Skipped && i.message.contains("Full Disk Access"));

    Ok(LoadedModuleData::Tweaks {
        report: ModuleReport {
            module: "tweaks".into(),
            dry_run: true,
            platform: platform.clone(),
            items,
        },
        meta: TweaksMeta {
            categories: categories_set.into_iter().collect(),
            selected_category: None,
            latest_backup_path: find_latest_tweak_backup(),
            rule_categories,
            has_fda_blocked,
        },
    })
}

/// Load live data for `module` on a background thread (zero UI blocking).
pub fn load_module_data(
    platform: &PlatformInfo,
    module: GuiModule,
    clean_profile: CleanProfile,
) -> Result<LoadedModuleData> {
    match module {
        GuiModule::Overview => Ok(LoadedModuleData::Standard(ModuleReport {
            module: "overview".into(),
            dry_run: true,
            platform: platform.clone(),
            items: Vec::new(),
        })),
        GuiModule::Setup => load_setup_data(platform),
        GuiModule::Update => Ok(LoadedModuleData::Standard(run_kayra_json(&[
            "update", "--check",
        ])?)),
        GuiModule::Clean => load_clean_data(platform, clean_profile),
        GuiModule::Doctor => Ok(LoadedModuleData::Standard(run_kayra_json(&["doctor"])?)),
        GuiModule::Backup => Ok(load_backup_data(platform)),
        GuiModule::Tweaks => load_tweaks_data(platform),
    }
}

/// Load recent history entries (newest first).
#[must_use]
pub fn load_history() -> Vec<HistoryEntry> {
    let mut entries = read_recent(&default_history_path(), 20).unwrap_or_default();
    entries.reverse();
    entries
}

/// Open macOS System Settings -> Privacy & Security -> Full Disk Access.
pub fn open_fda_settings() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
            .status()
            .context("failed to open System Settings")?;
    }
    Ok(())
}

/// Execute a confirmed [`PendingAction`] on a background thread, streaming live log lines.
#[allow(clippy::too_many_lines)]
pub fn execute_action_streaming<F>(
    platform: &PlatformInfo,
    action: &PendingAction,
    mut emit: F,
) -> Result<()>
where
    F: FnMut(String),
{
    match &action.kind {
        ActionKind::CleanRules { profile, targets } => {
            emit(format!(
                "Scanning and purging {} rule(s) under {:?} profile...",
                targets.len(),
                profile
            ));
            let catalog = load_clean_rules(None)?;
            let engine = AlazEngine::from_catalog(catalog, PlatformKind::current());
            let only = (!targets.is_empty()).then(|| targets.join(","));
            let summary = engine.purge_with_options(
                *profile,
                &PurgeOptions {
                    dry_run: false,
                    only,
                    skip: None,
                    backup_to: None,
                },
            )?;
            let entry = HistoryEntry::now(
                format!("clean:{}", profile_arg(*profile)),
                "ok",
                format!("removed={}", format_bytes(summary.total_removed_bytes)),
            );
            let _ = append_entry(&default_history_path(), &entry);
            emit(format!(
                "Alaz cleaned {} across {} rule(s).",
                format_bytes(summary.total_removed_bytes),
                summary.rules.len()
            ));
        }
        ActionKind::ApplyTweaks(targets) => {
            emit(format!(
                "Creating lossless backup and applying {} tweak(s)...",
                targets.len()
            ));
            let catalog = load_tweaks(None)?;
            let only = (!targets.is_empty()).then(|| targets.join(","));
            let rules = filter_rules(&catalog, platform.os, only.as_deref(), None)?;
            let backend = current_backend();
            let outcome = apply_tweaks(backend.as_ref(), &rules, &default_state_dir())?;
            if let Some(backup) = &outcome.backup_path {
                emit(format!("Backup saved: {}", backup.display()));
            }
            let entry = HistoryEntry::now(
                "tweaks:apply",
                if outcome.failed_count == 0 {
                    "ok"
                } else {
                    "warn"
                },
                format!(
                    "applied={} failed={}",
                    outcome.applied_count, outcome.failed_count
                ),
            );
            let _ = append_entry(&default_history_path(), &entry);
            emit(format!(
                "Applied {} tweak(s), {} failed.",
                outcome.applied_count, outcome.failed_count
            ));
            if outcome.failed_count > 0 {
                bail!("{} tweak(s) failed to apply", outcome.failed_count);
            }
        }
        ActionKind::RevertLatestTweaks(backup_path) => {
            emit(format!(
                "Reverting tweaks from {}...",
                backup_path.display()
            ));
            let backend = current_backend();
            let outcome = revert_tweaks(backend.as_ref(), backup_path)?;
            let entry = HistoryEntry::now(
                "tweaks:revert",
                if outcome.failed_count == 0 {
                    "ok"
                } else {
                    "warn"
                },
                format!(
                    "restored={} failed={}",
                    outcome.restored_count, outcome.failed_count
                ),
            );
            let _ = append_entry(&default_history_path(), &entry);
            emit(format!(
                "Restored {} key(s), {} failed.",
                outcome.restored_count, outcome.failed_count
            ));
            if outcome.failed_count > 0 {
                bail!("{} tweak(s) failed to revert", outcome.failed_count);
            }
        }
        ActionKind::CreateBackupSnapshot => {
            let output_root = expand_tilde(DEFAULT_BACKUP_ROOT);
            emit(format!(
                "Creating SHA-256 verified snapshot in {}...",
                output_root.display()
            ));
            let targets: Vec<(String, PathBuf)> = BACKUP_TARGETS
                .iter()
                .map(|raw| ((*raw).to_string(), expand_tilde(raw)))
                .filter(|(_, path)| path.symlink_metadata().is_ok())
                .collect();
            let mut extras: Vec<(&str, String)> = Vec::new();
            if let Some(brewfile) = capture_stdout("brew", &["bundle", "dump", "--file=-"]) {
                extras.push(("inventory/Brewfile", brewfile));
            }
            if let Some(mise) = capture_stdout("mise", &["ls", "--installed"]) {
                extras.push(("inventory/mise-installed.txt", mise));
            }
            let result = create_snapshot(&targets, &output_root, &extras)?;
            let entry = HistoryEntry::now(
                "backup:create",
                "ok",
                format!(
                    "files={} size={}",
                    result.files_copied,
                    format_bytes(result.total_bytes)
                ),
            );
            let _ = append_entry(&default_history_path(), &entry);
            emit(format!(
                "Snapshot created: {} ({} files, {} symlinks, {} checksums, {})",
                result.snapshot_dir.display(),
                result.files_copied,
                result.symlinks_recorded,
                result.checksums_written,
                format_bytes(result.total_bytes)
            ));
        }
        ActionKind::VerifyLatestBackup(snapshot_dir) => {
            emit(format!(
                "Verifying SHA256SUMS in {}...",
                snapshot_dir.display()
            ));
            let verify = verify_snapshot(snapshot_dir)?;
            if verify.is_ok() {
                emit(format!(
                    "Verified {} file(s) — 0 missing, 0 mismatched.",
                    verify.verified_count
                ));
            } else {
                for m in &verify.missing {
                    emit(format!("MISSING: {m}"));
                }
                for m in &verify.mismatched {
                    emit(format!("MISMATCH: {m}"));
                }
                bail!(
                    "verification failed ({} missing, {} mismatched)",
                    verify.missing.len(),
                    verify.mismatched.len()
                );
            }
        }
        ActionKind::ApplySetupPreset(preset) => {
            let bin = find_kayra_bin()?;
            run_streaming_command(
                &bin,
                &["setup", "--preset", preset, "--apply", "--yes"],
                &mut emit,
            )?;
        }
        ActionKind::ApplyUpdates(targets) => {
            let bin = find_kayra_bin()?;
            let mut args = vec![
                "update".to_string(),
                "--apply".to_string(),
                "--yes".to_string(),
            ];
            if !targets.is_empty() {
                args.push("--only".to_string());
                args.push(targets.join(","));
            }
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            run_streaming_command(&bin, &arg_refs, &mut emit)?;
        }
        ActionKind::DoctorAutoFix => {
            let bin = find_kayra_bin()?;
            run_streaming_command(&bin, &["doctor", "--fix"], &mut emit)?;
        }
    }
    Ok(())
}

fn run_streaming_command<F>(bin: &PathBuf, args: &[&str], emit: &mut F) -> Result<()>
where
    F: FnMut(String),
{
    emit(format!("$ kayra {}", args.join(" ")));
    let mut child = Command::new(bin)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("failed to spawn `{}`", bin.display()))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (tx, rx) = std::sync::mpsc::channel::<String>();

    let out_handle = stdout.map(|out| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = tx.send(line);
                }
            }
        })
    });

    let err_handle = stderr.map(|err| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = tx.send(format!("[stderr] {line}"));
                }
            }
        })
    });

    drop(tx);
    for line in rx {
        emit(line);
    }

    if let Some(h) = out_handle {
        let _ = h.join();
    }
    if let Some(h) = err_handle {
        let _ = h.join();
    }

    let status = child.wait()?;
    if !status.success() {
        bail!("command exited with {status}");
    }
    Ok(())
}

const fn profile_arg(profile: CleanProfile) -> &'static str {
    match profile {
        CleanProfile::Safe => "safe",
        CleanProfile::Developer => "developer",
        CleanProfile::Deep => "deep",
    }
}
