use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::{CheckStatus, DiagnosticItem, PlatformKind, Preset, PresetCatalog};

/// Snapshot of already-installed packages used to build an idempotent setup plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledInventory {
    pub brew_formulae: BTreeSet<String>,
    pub brew_casks: BTreeSet<String>,
    pub mise_tools: BTreeMap<String, Vec<String>>,
}

impl InstalledInventory {
    /// Parse newline-separated package names from `brew list --formula -1` or `brew list --cask -1`.
    #[must_use]
    pub fn parse_brew_list(stdout: &str) -> BTreeSet<String> {
        stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }

    /// Parse tabular output from `mise ls --installed` (`<tool> <version> ...`).
    #[must_use]
    pub fn parse_mise_ls(stdout: &str) -> BTreeMap<String, Vec<String>> {
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for line in stdout.lines() {
            let mut parts = line.split_whitespace();
            let Some(tool) = parts.next() else {
                continue;
            };
            let Some(version) = parts.next() else {
                continue;
            };
            if tool.eq_ignore_ascii_case("tool") && version.eq_ignore_ascii_case("version") {
                continue;
            }
            map.entry(tool.to_string())
                .or_default()
                .push(version.to_string());
        }
        map
    }

    /// Check whether a Homebrew formula (full tap name or short name) is already installed.
    #[must_use]
    pub fn has_brew_formula(&self, name: &str) -> bool {
        if self.brew_formulae.contains(name) {
            return true;
        }
        let short = name.rsplit('/').next().unwrap_or(name);
        self.brew_formulae
            .iter()
            .any(|installed| installed.rsplit('/').next().unwrap_or(installed) == short)
    }

    /// Check whether a Homebrew cask is already installed.
    #[must_use]
    pub fn has_brew_cask(&self, name: &str) -> bool {
        if self.brew_casks.contains(name) {
            return true;
        }
        let short = name.rsplit('/').next().unwrap_or(name);
        self.brew_casks
            .iter()
            .any(|installed| installed.rsplit('/').next().unwrap_or(installed) == short)
    }

    /// Check whether a `mise` tool matching the requested version prefix is already installed.
    #[must_use]
    pub fn has_mise_tool(&self, tool: &str, requested_version: &str) -> bool {
        let Some(versions) = self.mise_tools.get(tool) else {
            return false;
        };
        if versions.is_empty() {
            return false;
        }
        if requested_version == "latest" || requested_version == "stable" {
            return true;
        }
        versions.iter().any(|installed| {
            installed == requested_version
                || installed
                    .strip_prefix(requested_version)
                    .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('-'))
        })
    }
}

/// A single idempotent installation step in a [`SetupPlan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStep {
    pub id: String,
    pub manager: String,
    pub package: String,
    pub command: Vec<String>,
    pub already_installed: bool,
}

impl SetupStep {
    /// Render the shell command representation for display and dry-run output.
    #[must_use]
    pub fn command_line(&self) -> String {
        self.command.join(" ")
    }
}

/// Complete resolved setup plan for a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupPlan {
    pub preset_id: String,
    pub preset_name: String,
    pub steps: Vec<SetupStep>,
}

impl SetupPlan {
    /// Iterator over steps that still need to be executed.
    pub fn pending_steps(&self) -> impl Iterator<Item = &SetupStep> {
        self.steps.iter().filter(|s| !s.already_installed)
    }

    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending_steps().count()
    }

    #[must_use]
    pub fn installed_count(&self) -> usize {
        self.steps.iter().filter(|s| s.already_installed).count()
    }

    /// Convert the plan into standardized [`DiagnosticItem`] entries for CLI/JSON/TUI reporting.
    #[must_use]
    pub fn to_diagnostic_items(&self) -> Vec<DiagnosticItem> {
        self.steps
            .iter()
            .map(|step| {
                if step.already_installed {
                    DiagnosticItem {
                        id: step.id.clone(),
                        label: format!("{} ({})", step.package, step.manager),
                        status: CheckStatus::Ok,
                        message: "already installed (skipped)".into(),
                        remediation: None,
                    }
                } else {
                    DiagnosticItem {
                        id: step.id.clone(),
                        label: format!("{} ({})", step.package, step.manager),
                        status: CheckStatus::Warn,
                        message: format!("pending: {}", step.command_line()),
                        remediation: Some(step.command_line()),
                    }
                }
            })
            .collect()
    }
}

/// Resolve a preset by ID and validate platform compatibility.
pub fn resolve_preset<'a>(
    catalog: &'a PresetCatalog,
    preset_id: &str,
    platform: PlatformKind,
) -> Result<&'a Preset> {
    let Some(preset) = catalog.presets.iter().find(|p| p.id == preset_id) else {
        let available: Vec<&str> = catalog.presets.iter().map(|p| p.id.as_str()).collect();
        bail!(
            "unknown preset '{preset_id}' (available: {}; run `kayra setup --list`)",
            available.join(", ")
        );
    };

    if !preset.platforms.is_empty() && !preset.platforms.contains(&platform) {
        let supported: Vec<&str> = preset.platforms.iter().map(|p| p.as_str()).collect();
        bail!(
            "preset '{}' is not supported on '{}' (supported platforms: {})",
            preset.id,
            platform.as_str(),
            supported.join(", ")
        );
    }

    Ok(preset)
}

/// Build an idempotent [`SetupPlan`] for `preset` against the detected `installed` inventory.
#[must_use]
pub fn build_setup_plan(preset: &Preset, installed: &InstalledInventory) -> SetupPlan {
    let mut steps = Vec::new();

    for formula in &preset.brew_formulae {
        steps.push(SetupStep {
            id: format!("brew-formula:{formula}"),
            manager: "brew-formula".into(),
            package: formula.clone(),
            command: vec![
                "brew".into(),
                "install".into(),
                "--formula".into(),
                formula.clone(),
            ],
            already_installed: installed.has_brew_formula(formula),
        });
    }

    for cask in &preset.brew_casks {
        steps.push(SetupStep {
            id: format!("brew-cask:{cask}"),
            manager: "brew-cask".into(),
            package: cask.clone(),
            command: vec![
                "brew".into(),
                "install".into(),
                "--cask".into(),
                cask.clone(),
            ],
            already_installed: installed.has_brew_cask(cask),
        });
    }

    for (tool, version) in &preset.mise_tools {
        let spec = format!("{tool}@{version}");
        steps.push(SetupStep {
            id: format!("mise:{spec}"),
            manager: "mise".into(),
            package: spec.clone(),
            command: vec!["mise".into(), "use".into(), "--global".into(), spec],
            already_installed: installed.has_mise_tool(tool, version),
        });
    }

    SetupPlan {
        preset_id: preset.id.clone(),
        preset_name: preset.name.clone(),
        steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::load_presets;

    #[test]
    fn resolves_valid_and_rejects_unknown_or_incompatible_presets() {
        let catalog = load_presets(None).expect("embedded presets should load");

        let minimal = resolve_preset(&catalog, "minimal", PlatformKind::MacOs)
            .expect("minimal should resolve on macOS");
        assert_eq!(minimal.id, "minimal");

        let err = resolve_preset(&catalog, "nonexistent", PlatformKind::MacOs)
            .expect_err("unknown preset should fail");
        assert!(err.to_string().contains("unknown preset 'nonexistent'"));

        let err = resolve_preset(&catalog, "mobile", PlatformKind::Windows)
            .expect_err("mobile preset should reject Windows");
        assert!(err.to_string().contains("not supported on 'windows'"));
    }

    #[test]
    fn builds_idempotent_setup_plan_skipping_installed_packages() {
        let catalog = load_presets(None).expect("embedded presets should load");
        let minimal = resolve_preset(&catalog, "minimal", PlatformKind::MacOs)
            .expect("minimal should resolve");

        let inventory = InstalledInventory {
            brew_formulae: InstalledInventory::parse_brew_list("mise\nripgrep\ntmux\n"),
            brew_casks: InstalledInventory::parse_brew_list("ghostty\n"),
            mise_tools: InstalledInventory::parse_mise_ls(
                "node 24.1.0 ~/.config/mise/config.toml\n",
            ),
        };

        let plan = build_setup_plan(minimal, &inventory);
        assert_eq!(plan.preset_id, "minimal");
        assert_eq!(plan.installed_count(), 5);
        assert_eq!(plan.pending_count(), 4);

        let pending_cmds: Vec<String> = plan.pending_steps().map(SetupStep::command_line).collect();
        assert!(pending_cmds.contains(&"brew install --formula starship".to_string()));
        assert!(pending_cmds.contains(&"brew install --formula lazygit".to_string()));
        assert!(pending_cmds.contains(&"brew install --formula ncdu".to_string()));
        assert!(pending_cmds.contains(&"mise use --global uv@latest".to_string()));
    }

    #[test]
    fn mise_version_prefix_matching_avoids_false_positives() {
        let inventory = InstalledInventory {
            mise_tools: InstalledInventory::parse_mise_ls("node 240.0.0\njava zulu-17.54\n"),
            ..Default::default()
        };

        assert!(!inventory.has_mise_tool("node", "24"));
        assert!(inventory.has_mise_tool("java", "zulu-17"));
        assert!(inventory.has_mise_tool("node", "latest"));
    }
}
