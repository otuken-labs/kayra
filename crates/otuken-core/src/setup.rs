use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::fs_utils::expand_tilde;
use crate::model::{
    AppCatalog, AppEntry, AppKind, AppPresetBundle, CheckStatus, DiagnosticItem, PlatformKind,
    Preset, PresetCatalog, SetupSelectionFile,
};

/// Snapshot of already-installed packages used to build an idempotent setup plan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InstalledInventory {
    pub brew_formulae: BTreeSet<String>,
    pub brew_casks: BTreeSet<String>,
    pub mise_tools: BTreeMap<String, Vec<String>>,
    /// Mac App Store Adam IDs parsed from `mas list`.
    pub mas_apps: BTreeSet<String>,
    /// Lowercased `.app` bundle names discovered in `/Applications` and `~/Applications`.
    pub app_bundles: BTreeSet<String>,
    /// Executable names discovered on `PATH` (plus well-known macOS dirs like `/opt/podman/bin`).
    pub path_binaries: BTreeSet<String>,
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

    /// Parse numeric Mac App Store IDs from `mas list` (`497799835  Xcode (16.2)`).
    #[must_use]
    pub fn parse_mas_list(stdout: &str) -> BTreeSet<String> {
        stdout
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .filter(|tok| !tok.is_empty() && tok.chars().all(|c| c.is_ascii_digit()))
            .map(ToOwned::to_owned)
            .collect()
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

    /// Scan `/Applications`, `~/Applications`, and `PATH` directories to detect manually installed
    /// macOS `.app` bundles (e.g. `.dmg` installs) and CLI binaries (e.g. `/opt/podman/bin/podman`).
    pub fn scan_local_apps_and_binaries(&mut self) {
        let app_dirs = [
            PathBuf::from("/Applications"),
            expand_tilde("~/Applications"),
        ];
        for dir in app_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.filter_map(Result::ok) {
                    if let Some(name) = entry.file_name().to_str()
                        && Path::new(name)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                    {
                        self.app_bundles.insert(name.to_ascii_lowercase());
                    }
                }
            }
        }

        let mut bin_dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|paths| std::env::split_paths(&paths).collect())
            .unwrap_or_default();
        bin_dirs.push(PathBuf::from("/opt/podman/bin"));

        for dir in bin_dirs {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.filter_map(Result::ok) {
                    if let Some(name) = entry.file_name().to_str() {
                        self.path_binaries.insert(name.to_string());
                    }
                }
            }
        }
    }

    /// Check whether a catalog [`AppEntry`] is already installed on this host.
    #[must_use]
    pub fn has_app(&self, app: &AppEntry) -> bool {
        match app.kind {
            AppKind::BrewCask => {
                if self.has_brew_cask(&app.package) {
                    return true;
                }
                if let Some(bundle) = &app.app_bundle
                    && self.app_bundles.contains(&bundle.to_ascii_lowercase())
                {
                    return true;
                }
                let by_name = format!("{}.app", app.name.to_ascii_lowercase());
                let by_pkg = format!("{}.app", app.package.to_ascii_lowercase());
                self.app_bundles.contains(&by_name) || self.app_bundles.contains(&by_pkg)
            }
            AppKind::BrewFormula => {
                if self.has_brew_formula(&app.package) {
                    return true;
                }
                let bin = app.binary.as_deref().unwrap_or(&app.package);
                self.path_binaries.contains(bin)
            }
            AppKind::Mise => {
                let ver = app.version.as_deref().unwrap_or("latest");
                if ver == "lts" {
                    self.mise_tools
                        .get(&app.package)
                        .is_some_and(|v| !v.is_empty())
                } else {
                    self.has_mise_tool(&app.package, ver)
                }
            }
            AppKind::Mas => {
                if self.mas_apps.contains(&app.package) {
                    return true;
                }
                if let Some(bundle) = &app.app_bundle
                    && self.app_bundles.contains(&bundle.to_ascii_lowercase())
                {
                    return true;
                }
                let by_name = format!("{}.app", app.name.to_ascii_lowercase());
                self.app_bundles.contains(&by_name)
            }
        }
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

/// Default path for exported GUI/CLI setup selections (`~/.config/kayra/setup-selection.yaml`).
#[must_use]
pub fn default_selection_path() -> PathBuf {
    expand_tilde("~/.config/kayra/setup-selection.yaml")
}

/// Default path for user-defined custom setup presets (`~/.config/kayra/custom-presets.yaml`).
#[must_use]
pub fn default_custom_presets_path() -> PathBuf {
    expand_tilde("~/.config/kayra/custom-presets.yaml")
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CustomPresetsFile {
    #[serde(default)]
    presets: Vec<AppPresetBundle>,
}

/// Load user-defined custom setup presets from `path` (empty if the file does not exist).
pub fn load_custom_presets(path: &Path) -> Result<Vec<AppPresetBundle>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read custom presets {}", path.display()))?;
    let parsed: CustomPresetsFile = serde_yaml::from_str(&raw)
        .with_context(|| format!("failed to parse custom presets {}", path.display()))?;
    Ok(parsed.presets)
}

/// Save or update a user-defined custom preset bundle in `path`.
pub fn save_custom_preset(path: &Path, bundle: AppPresetBundle) -> Result<Vec<AppPresetBundle>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!(
                "failed to create custom presets directory {}",
                parent.display()
            )
        })?;
    }
    let mut presets = load_custom_presets(path).unwrap_or_default();
    if let Some(existing) = presets.iter_mut().find(|p| p.id == bundle.id) {
        *existing = bundle;
    } else {
        presets.push(bundle);
    }
    let yaml = serde_yaml::to_string(&CustomPresetsFile {
        presets: presets.clone(),
    })
    .context("failed to serialize custom presets")?;
    fs::write(path, yaml)
        .with_context(|| format!("failed to write custom presets {}", path.display()))?;
    Ok(presets)
}

/// Persist a sorted, deduplicated list of selected app IDs to YAML.
pub fn save_selection_file(path: &Path, app_ids: &[String]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!(
                "failed to create setup selection directory {}",
                parent.display()
            )
        })?;
    }
    let unique: BTreeSet<String> = app_ids
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let payload = SetupSelectionFile {
        version: 1,
        apps: unique.into_iter().collect(),
    };
    let yaml = serde_yaml::to_string(&payload).context("failed to serialize setup selection")?;
    fs::write(path, yaml)
        .with_context(|| format!("failed to write setup selection {}", path.display()))?;
    Ok(())
}

/// Load a previously exported [`SetupSelectionFile`] from YAML.
pub fn load_selection_file(path: &Path) -> Result<SetupSelectionFile> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read setup selection {}", path.display()))?;
    serde_yaml::from_str(&raw)
        .with_context(|| format!("failed to parse setup selection {}", path.display()))
}

/// Build an idempotent [`SetupPlan`] for specific app IDs from `catalog/apps.yaml`.
pub fn build_apps_setup_plan(
    catalog: &AppCatalog,
    app_ids: &[String],
    installed: &InstalledInventory,
) -> Result<SetupPlan> {
    let mut seen = BTreeSet::new();
    let mut steps = Vec::new();

    for raw_id in app_ids {
        let id = raw_id.trim();
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        let Some(app) = catalog.apps.iter().find(|a| a.id == id) else {
            bail!("unknown app '{id}' in apps catalog (run `kayra setup --list` to inspect IDs)");
        };
        let (manager, package, command) = match app.kind {
            AppKind::BrewCask => (
                "brew-cask",
                app.package.clone(),
                vec![
                    "brew".into(),
                    "install".into(),
                    "--cask".into(),
                    app.package.clone(),
                ],
            ),
            AppKind::BrewFormula => (
                "brew-formula",
                app.package.clone(),
                vec![
                    "brew".into(),
                    "install".into(),
                    "--formula".into(),
                    app.package.clone(),
                ],
            ),
            AppKind::Mise => {
                let ver = app.version.as_deref().unwrap_or("latest");
                let spec = format!("{}@{ver}", app.package);
                (
                    "mise",
                    spec.clone(),
                    vec!["mise".into(), "use".into(), "--global".into(), spec],
                )
            }
            AppKind::Mas => (
                "mas",
                app.package.clone(),
                vec!["mas".into(), "install".into(), app.package.clone()],
            ),
        };
        steps.push(SetupStep {
            id: app.id.clone(),
            manager: manager.into(),
            package,
            command,
            already_installed: installed.has_app(app),
        });
    }

    Ok(SetupPlan {
        preset_id: "apps".into(),
        preset_name: format!("Selected Apps ({})", steps.len()),
        steps,
    })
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
            ..Default::default()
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

    #[test]
    fn builds_apps_setup_plan_and_rejects_unknown_ids() {
        let catalog = crate::catalog::load_apps(None).expect("apps catalog");
        let inventory = InstalledInventory {
            brew_formulae: InstalledInventory::parse_brew_list("ripgrep\n"),
            brew_casks: InstalledInventory::parse_brew_list("ghostty\n"),
            mise_tools: InstalledInventory::parse_mise_ls("node 24.24.0\n"),
            mas_apps: InstalledInventory::parse_mas_list("497799835  Xcode (16.2)\n"),
            app_bundles: ["obsidian.app".to_string()].into_iter().collect(),
            path_binaries: ["podman".to_string()].into_iter().collect(),
        };

        let ids = vec![
            "ghostty".into(),
            "ripgrep".into(),
            "node".into(),
            "obsidian".into(),
            "podman".into(),
            "xcode".into(),
            "zed".into(),
        ];
        let plan = build_apps_setup_plan(&catalog, &ids, &inventory).expect("apps plan");
        assert_eq!(plan.installed_count(), 6);
        assert_eq!(plan.pending_count(), 1);
        assert_eq!(
            plan.pending_steps().next().expect("zed").command_line(),
            "brew install --cask zed"
        );

        let err = build_apps_setup_plan(&catalog, &["nonexistent-app".into()], &inventory)
            .expect_err("unknown app should fail");
        assert!(err.to_string().contains("nonexistent-app"));
    }

    #[test]
    fn selection_file_round_trips_sorted_and_deduplicated() {
        let dir =
            std::env::temp_dir().join(format!("kayra-setup-selection-test-{}", std::process::id()));
        let path = dir.join("setup-selection.yaml");
        save_selection_file(&path, &["zed".into(), "ghostty".into(), "zed".into()])
            .expect("save selection");
        let loaded = load_selection_file(&path).expect("load selection");
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.apps, vec!["ghostty".to_string(), "zed".to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }
}
