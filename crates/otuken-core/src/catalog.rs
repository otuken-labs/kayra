use std::path::Path;

use anyhow::{Context, Result};

use crate::model::{CleanCatalog, DoctorCatalog, PresetCatalog};

const DEFAULT_PRESETS_YAML: &str = include_str!("../../../catalog/presets.yaml");
const DEFAULT_CLEAN_RULES_YAML: &str = include_str!("../../../catalog/clean-rules.yaml");
const DEFAULT_DOCTOR_RULES_YAML: &str = include_str!("../../../catalog/doctor-rules.yaml");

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalogs_parse_cleanly() {
        let presets = load_presets(None).expect("presets should parse");
        assert_ne!(presets.presets.len(), 0);

        let clean = load_clean_rules(None).expect("clean rules should parse");
        assert_ne!(clean.rules.len(), 0);
        assert_ne!(clean.whitelist.paths.len(), 0);

        let doctor = load_doctor_rules(None).expect("doctor rules should parse");
        assert_ne!(doctor.checks.len(), 0);
    }
}
