use std::path::Path;

use anyhow::{Context, Result};

use serde::Deserialize;

use crate::model::{
    AppCatalog, AppEntry, AppPresetBundle, CleanCatalog, DockLayout, DoctorCatalog, PresetCatalog,
    TweakCatalog,
};

const APPS_PRESETS_YAML: &str = include_str!("../catalog/apps/presets.yaml");
const APPS_CATEGORY_YAMLS: [&str; 6] = [
    include_str!("../catalog/apps/editors-terminals.yaml"),
    include_str!("../catalog/apps/runtimes.yaml"),
    include_str!("../catalog/apps/utilities.yaml"),
    include_str!("../catalog/apps/containers-cloud.yaml"),
    include_str!("../catalog/apps/browsers.yaml"),
    include_str!("../catalog/apps/communication-media.yaml"),
];
const DEFAULT_PRESETS_YAML: &str = include_str!("../catalog/presets.yaml");
const DEFAULT_CLEAN_RULES_YAML: &str = include_str!("../catalog/clean-rules.yaml");
const DEFAULT_DOCTOR_RULES_YAML: &str = include_str!("../catalog/doctor-rules.yaml");
const DEFAULT_TWEAKS_YAML: &str = include_str!("../catalog/tweaks.yaml");

#[derive(Debug, Deserialize)]
struct CategoryAppsFile {
    apps: Vec<AppEntry>,
}

#[derive(Debug, Deserialize)]
struct PresetsBundleFile {
    #[serde(default)]
    presets: Vec<AppPresetBundle>,
}

/// Load categorized macOS apps & runtimes from an optional custom path, falling back to the
/// modular embedded `catalog/apps/*.yaml` files + any user custom presets.
pub fn load_apps(path: Option<&Path>) -> Result<AppCatalog> {
    if let Some(p) = path {
        let content = std::fs::read_to_string(p)
            .with_context(|| format!("failed to read apps catalog {}", p.display()))?;
        return serde_yaml::from_str(&content)
            .with_context(|| format!("failed to parse apps catalog {}", p.display()));
    }

    let presets_file: PresetsBundleFile = serde_yaml::from_str(APPS_PRESETS_YAML)
        .context("failed to parse embedded apps/presets.yaml")?;
    let mut presets = presets_file.presets;

    let mut apps = Vec::new();
    for raw in APPS_CATEGORY_YAMLS {
        let cat: CategoryAppsFile =
            serde_yaml::from_str(raw).context("failed to parse embedded apps category YAML")?;
        apps.extend(cat.apps);
    }

    if let Ok(custom) =
        crate::setup::load_custom_presets(&crate::setup::default_custom_presets_path())
    {
        for bundle in custom {
            if !presets.iter().any(|p| p.id == bundle.id) {
                presets.push(bundle);
            }
        }
    }

    Ok(AppCatalog { presets, apps })
}

/// Load presets from an optional custom path, falling back to the embedded catalog.
pub fn load_presets(path: Option<&Path>) -> Result<PresetCatalog> {
    match path {
        Some(p) => {
            let content = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read preset catalog {}", p.display()))?;
            serde_yaml::from_str(&content)
                .with_context(|| format!("failed to parse preset catalog {}", p.display()))
        }
        None => {
            serde_yaml::from_str(DEFAULT_PRESETS_YAML).context("failed to parse embedded presets")
        }
    }
}

/// Load cleanup rules from an optional custom path, falling back to the embedded catalog.
pub fn load_clean_rules(path: Option<&Path>) -> Result<CleanCatalog> {
    match path {
        Some(p) => {
            let content = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read clean rules {}", p.display()))?;
            serde_yaml::from_str(&content)
                .with_context(|| format!("failed to parse clean rules {}", p.display()))
        }
        None => serde_yaml::from_str(DEFAULT_CLEAN_RULES_YAML)
            .context("failed to parse embedded clean rules"),
    }
}

/// Load doctor rules from an optional custom path, falling back to the embedded catalog.
pub fn load_doctor_rules(path: Option<&Path>) -> Result<DoctorCatalog> {
    match path {
        Some(p) => {
            let content = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read doctor rules {}", p.display()))?;
            serde_yaml::from_str(&content)
                .with_context(|| format!("failed to parse doctor rules {}", p.display()))
        }
        None => serde_yaml::from_str(DEFAULT_DOCTOR_RULES_YAML)
            .context("failed to parse embedded doctor rules"),
    }
}

/// Load OS tweak rules from an optional custom path, falling back to the embedded catalog.
pub fn load_tweaks(path: Option<&Path>) -> Result<TweakCatalog> {
    match path {
        Some(p) => {
            let content = std::fs::read_to_string(p)
                .with_context(|| format!("failed to read tweaks catalog {}", p.display()))?;
            serde_yaml::from_str(&content)
                .with_context(|| format!("failed to parse tweaks catalog {}", p.display()))
        }
        None => serde_yaml::from_str(DEFAULT_TWEAKS_YAML)
            .context("failed to parse embedded tweaks catalog"),
    }
}

/// Load an opt-in macOS Dock layout YAML file.
pub fn load_dock_layout(path: &Path) -> Result<DockLayout> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read dock layout {}", path.display()))?;
    serde_yaml::from_str(&content)
        .with_context(|| format!("failed to parse dock layout {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalogs_parse_cleanly() {
        let apps = load_apps(None).expect("apps catalog should parse");
        assert_ne!(apps.apps.len(), 0);
        assert_ne!(apps.presets.len(), 0);
        let ids: std::collections::BTreeSet<&str> =
            apps.apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids.len(), apps.apps.len(), "app IDs must be unique");
        for bundle in &apps.presets {
            for app_id in &bundle.apps {
                assert!(
                    ids.contains(app_id.as_str()),
                    "preset '{}' references unknown app '{app_id}'",
                    bundle.id
                );
            }
        }

        let presets = load_presets(None).expect("presets should parse");
        assert_ne!(presets.presets.len(), 0);

        let clean = load_clean_rules(None).expect("clean rules should parse");
        assert_ne!(clean.rules.len(), 0);
        assert_ne!(clean.whitelist.paths.len(), 0);

        let doctor = load_doctor_rules(None).expect("doctor rules should parse");
        assert_ne!(doctor.checks.len(), 0);

        let tweaks = load_tweaks(None).expect("tweaks catalog should parse");
        assert_ne!(tweaks.tweaks.len(), 0);
    }
}
