use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Supported target operating systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlatformKind {
    MacOs,
    Linux,
    Windows,
}

impl PlatformKind {
    /// Detect the current host operating system at compile time.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacOs => "macos",
            Self::Linux => "linux",
            Self::Windows => "windows",
        }
    }
}

/// Summary metadata about the host platform.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformInfo {
    pub os: PlatformKind,
    pub arch: String,
    pub home_dir: Option<String>,
}

/// Severity/outcome for any check, update, or diagnostic item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Ok,
    Warn,
    Error,
    Skipped,
}

/// Individual diagnostic or status item produced by a module.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticItem {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
}

/// Standardized module report for both human and `--json` output.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleReport {
    pub module: String,
    pub dry_run: bool,
    pub platform: PlatformInfo,
    pub items: Vec<DiagnosticItem>,
}

impl ModuleReport {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|i| i.status == CheckStatus::Error)
    }

    #[must_use]
    pub fn warning_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.status == CheckStatus::Warn)
            .count()
    }
}

/// Risk classification for disk cleanup rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    Zero,
    Low,
    Medium,
    High,
}

/// Declarative environment setup preset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub platforms: Vec<PlatformKind>,
    #[serde(default)]
    pub brew_formulae: Vec<String>,
    #[serde(default)]
    pub brew_casks: Vec<String>,
    #[serde(default)]
    pub mise_tools: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetCatalog {
    pub presets: Vec<Preset>,
}

/// Package manager backing an entry in `catalog/apps.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppKind {
    BrewCask,
    BrewFormula,
    Mise,
    Mas,
}

impl AppKind {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BrewCask => "cask",
            Self::BrewFormula => "formula",
            Self::Mise => "mise",
            Self::Mas => "mas",
        }
    }
}

/// Single installable app or runtime entry in `catalog/apps.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub kind: AppKind,
    pub package: String,
    #[serde(default)]
    pub version: Option<String>,
    /// Optional macOS `.app` bundle name (e.g. `Visual Studio Code.app`) for `/Applications` detection.
    #[serde(default)]
    pub app_bundle: Option<String>,
    /// Optional CLI executable name (e.g. `rg` for `ripgrep`) for `PATH` detection.
    #[serde(default)]
    pub binary: Option<String>,
    #[serde(default)]
    pub foss: bool,
}

/// Quick-select preset bundle referencing app IDs from `catalog/apps.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPresetBundle {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub apps: Vec<String>,
}

/// Root structure of `catalog/apps.yaml` (Ninite / WinUtil-style catalog).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppCatalog {
    #[serde(default)]
    pub presets: Vec<AppPresetBundle>,
    pub apps: Vec<AppEntry>,
}

/// Exported/imported user selection manifest (`~/.config/kayra/setup-selection.yaml`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SetupSelectionFile {
    pub version: u32,
    pub apps: Vec<String>,
}

/// Whitelist configuration preventing destructive actions on protected paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanWhitelist {
    #[serde(default)]
    pub paths: Vec<String>,
}

/// Declarative disk cleanup rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanRule {
    pub id: String,
    pub category: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub platforms: Vec<PlatformKind>,
    #[serde(default)]
    pub paths: Vec<String>,
    pub risk: RiskLevel,
    #[serde(default)]
    pub auto_rebuild: bool,
    /// Optional number of newest versioned subdirectories to preserve (e.g. Android NDK).
    #[serde(default)]
    pub keep_latest: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanCatalog {
    #[serde(default)]
    pub whitelist: CleanWhitelist,
    pub rules: Vec<CleanRule>,
}

/// Declarative doctor check metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorRule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub platforms: Vec<PlatformKind>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCatalog {
    pub checks: Vec<DoctorRule>,
}

/// Typed representation for OS preference values in `catalog/tweaks.yaml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TweakValueType {
    Bool,
    Int,
    Float,
    String,
}

/// Declarative, reversible OS tweak rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TweakRule {
    pub id: String,
    pub category: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub platforms: Vec<PlatformKind>,
    pub risk: RiskLevel,
    pub domain: String,
    pub key: String,
    pub value_type: TweakValueType,
    pub value: String,
    #[serde(default)]
    pub requires_elevation: bool,
    #[serde(default)]
    pub requires_full_disk_access: bool,
    #[serde(default)]
    pub restart_services: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TweakCatalog {
    pub tweaks: Vec<TweakRule>,
}

/// Optional user-supplied macOS Dock layout section.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockSection {
    pub name: String,
    #[serde(default)]
    pub apps: Vec<String>,
}

/// Optional user-supplied macOS Dock layout specification (`--dock <layout.yaml>`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockLayout {
    #[serde(default = "default_true")]
    pub add_spacers: bool,
    pub sections: Vec<DockSection>,
}

const fn default_true() -> bool {
    true
}
