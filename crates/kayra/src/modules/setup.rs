use std::path::Path;

use anyhow::{Result, bail};
use otuken_core::catalog::load_presets;
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};

use super::render_report;

pub fn run(
    platform: &PlatformInfo,
    list: bool,
    preset_id: Option<&str>,
    catalog_path: Option<&Path>,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    let catalog = load_presets(catalog_path)?;

    if list || preset_id.is_none() {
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
                remediation: None,
            })
            .collect();

        let report = ModuleReport {
            module: "setup".into(),
            dry_run,
            platform: platform.clone(),
            items,
        };
        return render_report(&report, json);
    }

    let wanted = preset_id.unwrap_or_default();
    let Some(preset) = catalog.presets.iter().find(|p| p.id == wanted) else {
        bail!("unknown preset '{wanted}' (run `kayra setup --list` to view available presets)");
    };

    let mut items = Vec::new();
    if !preset.brew_formulae.is_empty() {
        items.push(DiagnosticItem {
            id: "brew-formulae".into(),
            label: "Homebrew Formulae".into(),
            status: CheckStatus::Ok,
            message: preset.brew_formulae.join(", "),
            remediation: None,
        });
    }
    if !preset.brew_casks.is_empty() {
        items.push(DiagnosticItem {
            id: "brew-casks".into(),
            label: "Homebrew Casks".into(),
            status: CheckStatus::Ok,
            message: preset.brew_casks.join(", "),
            remediation: None,
        });
    }
    if !preset.mise_tools.is_empty() {
        let tools: Vec<String> = preset
            .mise_tools
            .iter()
            .map(|(k, v)| format!("{k}@{v}"))
            .collect();
        items.push(DiagnosticItem {
            id: "mise-tools".into(),
            label: "mise Tools".into(),
            status: CheckStatus::Ok,
            message: tools.join(", "),
            remediation: None,
        });
    }

    let report = ModuleReport {
        module: format!("setup:{}", preset.id),
        dry_run,
        platform: platform.clone(),
        items,
    };
    render_report(&report, json)
}
