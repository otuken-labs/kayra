use std::collections::BTreeSet;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// Supported update sections orchestrated by `kayra update`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateSection {
    BrewFormulae,
    BrewCasks,
    Mise,
    Npm,
    Pnpm,
    Pods,
    Vscode,
    Skills,
}

impl UpdateSection {
    /// Canonical execution order of all update sections.
    pub const ALL: [Self; 8] = [
        Self::BrewFormulae,
        Self::BrewCasks,
        Self::Mise,
        Self::Npm,
        Self::Pnpm,
        Self::Pods,
        Self::Vscode,
        Self::Skills,
    ];

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::BrewFormulae => "brew-formulae",
            Self::BrewCasks => "brew-casks",
            Self::Mise => "mise",
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Pods => "pods",
            Self::Vscode => "vscode",
            Self::Skills => "skills",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::BrewFormulae => "Homebrew Formulae",
            Self::BrewCasks => "Homebrew Casks",
            Self::Mise => "mise Runtimes",
            Self::Npm => "npm Global Packages",
            Self::Pnpm => "pnpm Global Packages",
            Self::Pods => "CocoaPods (mise Ruby)",
            Self::Vscode => "VS Code Extensions",
            Self::Skills => "Global Agent Skills",
        }
    }

    /// Parse a single CLI token (supporting group aliases like `brew`).
    pub fn parse_token(token: &str) -> Result<Vec<Self>> {
        match token.trim().to_ascii_lowercase().as_str() {
            "brew" => Ok(vec![Self::BrewFormulae, Self::BrewCasks]),
            "brew-formulae" | "formulae" => Ok(vec![Self::BrewFormulae]),
            "brew-casks" | "casks" => Ok(vec![Self::BrewCasks]),
            "mise" => Ok(vec![Self::Mise]),
            "npm" => Ok(vec![Self::Npm]),
            "pnpm" | "pnpm-global" => Ok(vec![Self::Pnpm]),
            "pods" | "cocoapods" => Ok(vec![Self::Pods]),
            "vscode" | "code" => Ok(vec![Self::Vscode]),
            "skills" => Ok(vec![Self::Skills]),
            other => bail!(
                "unknown update section '{other}' (valid: brew, brew-formulae, brew-casks, mise, npm, pnpm, pods, vscode, skills)"
            ),
        }
    }
}

/// Resolve the active list of [`UpdateSection`]s from optional `--only` and `--skip` CSV lists.
pub fn resolve_sections(only: Option<&str>, skip: Option<&str>) -> Result<Vec<UpdateSection>> {
    let mut selected: BTreeSet<UpdateSection> = match only {
        Some(raw) => {
            let mut set = BTreeSet::new();
            for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
                for section in UpdateSection::parse_token(token)? {
                    set.insert(section);
                }
            }
            if set.is_empty() {
                bail!("--only requires at least one valid section name");
            }
            set
        }
        None => UpdateSection::ALL.into_iter().collect(),
    };

    if let Some(raw) = skip {
        for token in raw.split(',').map(str::trim).filter(|t| !t.is_empty()) {
            for section in UpdateSection::parse_token(token)? {
                selected.remove(&section);
            }
        }
    }

    Ok(UpdateSection::ALL
        .into_iter()
        .filter(|s| selected.contains(s))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_all_sections_in_canonical_order() {
        let sections = resolve_sections(None, None).expect("default sections should resolve");
        assert_eq!(sections, UpdateSection::ALL);
    }

    #[test]
    fn expands_brew_alias_and_applies_skip() {
        let sections =
            resolve_sections(Some("brew,mise"), Some("brew-casks")).expect("filter should work");
        assert_eq!(
            sections,
            vec![UpdateSection::BrewFormulae, UpdateSection::Mise]
        );
    }

    #[test]
    fn rejects_unknown_section_names() {
        let err =
            resolve_sections(Some("brew,unknown"), None).expect_err("unknown section should fail");
        assert!(err.to_string().contains("unknown update section 'unknown'"));
    }
}
