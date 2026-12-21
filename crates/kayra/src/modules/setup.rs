use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Result, bail};
use otuken_core::catalog::{load_apps, load_presets};
use otuken_core::history::{HistoryEntry, append_entry, default_history_path};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};
use otuken_core::setup::{
    InstalledInventory, SetupPlan, build_apps_setup_plan, build_setup_plan, load_selection_file,
    resolve_preset, save_selection_file,
};
use tokio::process::Command;

use super::{prompt_confirm, render_report};

#[derive(Debug, Clone)]
pub struct SetupOptions {
    pub preset_id: Option<String>,
    pub apps: Vec<String>,
    pub file: Option<PathBuf>,
    pub export: Option<PathBuf>,
    pub catalog_path: Option<PathBuf>,
    pub dry_run: bool,
    pub yes: bool,
    pub json: bool,
}

async fn capture_stdout(bin: &str, args: &[&str]) -> String {
    if which::which(bin).is_err() {
        return String::new();
    }
    match Command::new(bin).args(args).output().await {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => String::new(),
    }
}

/// Detect currently installed Homebrew formulae, Homebrew casks, and `mise` tools in parallel.
pub async fn detect_inventory() -> InstalledInventory {
    let (formulae_raw, casks_raw, mise_raw, mas_raw) = tokio::join!(
        capture_stdout("brew", &["list", "--formula", "-1"]),
        capture_stdout("brew", &["list", "--cask", "-1"]),
        capture_stdout("mise", &["ls", "--installed"]),
        capture_stdout("mas", &["list"]),
    );

    let mut inv = InstalledInventory {
        brew_formulae: InstalledInventory::parse_brew_list(&formulae_raw),
        brew_casks: InstalledInventory::parse_brew_list(&casks_raw),
        mise_tools: InstalledInventory::parse_mise_ls(&mise_raw),
        mas_apps: InstalledInventory::parse_mas_list(&mas_raw),
        ..Default::default()
    };
    inv.scan_local_apps_and_binaries();
    inv
}

/// Build a read-only preset list [`ModuleReport`] for the host platform.
pub fn list_report(platform: &PlatformInfo, catalog_path: Option<&Path>) -> Result<ModuleReport> {
    let catalog = load_presets(catalog_path)?;
    let items = catalog
        .presets
        .iter()
        .filter(|p| p.platforms.is_empty() || p.platforms.contains(&platform.os))
        .map(|p| DiagnosticItem {
            id: p.id.clone(),
            label: p.name.clone(),
            status: CheckStatus::Ok,
            message: format!(
                "{} (formulae: {}, casks: {}, mise tools: {})",
                p.description,
                p.brew_formulae.len(),
                p.brew_casks.len(),
                p.mise_tools.len()
            ),
            remediation: Some(format!("kayra setup --preset {} --apply", p.id)),
        })
        .collect();

    Ok(ModuleReport {
        module: "setup".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    })
}

/// Build an idempotent [`SetupPlan`] for `preset_id` against the current host inventory.
pub async fn plan_preset(
    platform: &PlatformInfo,
    preset_id: &str,
    catalog_path: Option<&Path>,
) -> Result<SetupPlan> {
    let catalog = load_presets(catalog_path)?;
    let preset = resolve_preset(&catalog, preset_id, platform.os)?;
    let inventory = detect_inventory().await;
    Ok(build_setup_plan(preset, &inventory))
}

async fn execute_step(command: &[String], capture: bool) -> Result<()> {
    let Some((bin, args)) = command.split_first() else {
        bail!("empty setup command");
    };
    if which::which(bin).is_err() {
        bail!("'{bin}' not found on PATH");
    }

    if capture {
        let out = Command::new(bin).args(args).output().await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            bail!(
                "command `{}` exited with {}{}",
                command.join(" "),
                out.status,
                if stderr.is_empty() {
                    String::new()
                } else {
                    format!(": {stderr}")
                }
            );
        }
    } else {
        let status = Command::new(bin)
            .args(args)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .await?;
        if !status.success() {
            bail!("command `{}` exited with {status}", command.join(" "));
        }
    }
    Ok(())
}

fn declined_report(platform: &PlatformInfo, plan: &SetupPlan) -> ModuleReport {
    let items = plan
        .steps
        .iter()
        .map(|step| DiagnosticItem {
            id: step.id.clone(),
            label: format!("{} ({})", step.package, step.manager),
            status: if step.already_installed {
                CheckStatus::Ok
            } else {
                CheckStatus::Skipped
            },
            message: if step.already_installed {
                "already installed (skipped)".into()
            } else {
                "declined by user".into()
            },
            remediation: None,
        })
        .collect();
    ModuleReport {
        module: format!("setup:{}", plan.preset_id),
        dry_run: false,
        platform: platform.clone(),
        items,
    }
}

async fn apply_plan(platform: &PlatformInfo, plan: &SetupPlan, json: bool) -> Result<()> {
    let mut items = Vec::with_capacity(plan.steps.len());
    let mut failed_count = 0_usize;
    let mut applied_count = 0_usize;

    for step in &plan.steps {
        if step.already_installed {
            items.push(DiagnosticItem {
                id: step.id.clone(),
                label: format!("{} ({})", step.package, step.manager),
                status: CheckStatus::Ok,
                message: "already installed (skipped)".into(),
                remediation: None,
            });
            continue;
        }

        if !json {
            println!("==> Running: {}", step.command_line());
        }
        match execute_step(&step.command, json).await {
            Ok(()) => {
                applied_count += 1;
                items.push(DiagnosticItem {
                    id: step.id.clone(),
                    label: format!("{} ({})", step.package, step.manager),
                    status: CheckStatus::Ok,
                    message: "installed".into(),
                    remediation: None,
                });
            }
            Err(err) => {
                failed_count += 1;
                items.push(DiagnosticItem {
                    id: step.id.clone(),
                    label: format!("{} ({})", step.package, step.manager),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: Some(step.command_line()),
                });
            }
        }
    }

    let history_status = if failed_count == 0 {
        "ok"
    } else {
        "partial_failure"
    };
    let entry = HistoryEntry::now(
        format!("setup:{}", plan.preset_id),
        history_status,
        format!(
            "installed={applied_count}, skipped={}, failed={failed_count}",
            plan.installed_count()
        ),
    );
    let _ = append_entry(&default_history_path(), &entry);

    let report = ModuleReport {
        module: format!("setup:{}", plan.preset_id),
        dry_run: false,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)?;

    if failed_count > 0 {
        bail!(
            "{failed_count} setup step(s) failed for preset '{}'",
            plan.preset_id
        );
    }
    Ok(())
}

pub async fn run(platform: &PlatformInfo, opts: SetupOptions) -> Result<()> {
    if let Some(export_path) = opts.export.as_deref() {
        let catalog = load_apps(opts.catalog_path.as_deref())?;
        let app_ids = if opts.apps.is_empty() {
            let inventory = detect_inventory().await;
            catalog
                .apps
                .iter()
                .filter(|app| inventory.has_app(app))
                .map(|app| app.id.clone())
                .collect()
        } else {
            opts.apps.clone()
        };
        save_selection_file(export_path, &app_ids)?;
        let report = ModuleReport {
            module: "setup:export".into(),
            dry_run: false,
            platform: platform.clone(),
            items: vec![DiagnosticItem {
                id: "export".into(),
                label: "Setup Selection Export".into(),
                status: CheckStatus::Ok,
                message: format!(
                    "exported {} app(s) to {}",
                    app_ids.len(),
                    export_path.display()
                ),
                remediation: None,
            }],
        };
        return render_report(&report, opts.json);
    }

    let plan = if let Some(file_path) = opts.file.as_deref() {
        let selection = load_selection_file(file_path)?;
        let catalog = load_apps(opts.catalog_path.as_deref())?;
        let inventory = detect_inventory().await;
        build_apps_setup_plan(&catalog, &selection.apps, &inventory)?
    } else if !opts.apps.is_empty() {
        let catalog = load_apps(opts.catalog_path.as_deref())?;
        let inventory = detect_inventory().await;
        build_apps_setup_plan(&catalog, &opts.apps, &inventory)?
    } else if let Some(wanted) = opts.preset_id.as_deref() {
        plan_preset(platform, wanted, opts.catalog_path.as_deref()).await?
    } else {
        let report = list_report(platform, opts.catalog_path.as_deref())?;
        return render_report(&report, opts.json);
    };

    if opts.dry_run || plan.pending_count() == 0 {
        let report = ModuleReport {
            module: format!("setup:{}", plan.preset_id),
            dry_run: opts.dry_run,
            platform: platform.clone(),
            items: plan.to_diagnostic_items(),
        };
        return render_report(&report, opts.json);
    }

    if !opts.yes && !opts.json {
        println!(
            "Preset '{}' ({}) has {} pending step(s) ({} already installed):",
            plan.preset_id,
            plan.preset_name,
            plan.pending_count(),
            plan.installed_count()
        );
        for step in plan.pending_steps() {
            println!("  • {}", step.command_line());
        }
        if !prompt_confirm(&format!("Apply {} setup step(s)?", plan.pending_count()))? {
            let report = declined_report(platform, &plan);
            return render_report(&report, opts.json);
        }
    }

    apply_plan(platform, &plan, opts.json).await
}
