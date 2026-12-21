use std::fs;
use std::process::Stdio;

use anyhow::{Result, bail};
use otuken_core::fs_utils::expand_tilde;
use otuken_core::history::{HistoryEntry, append_entry, default_history_path, read_recent};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};
use otuken_core::update::{UpdateSection, resolve_sections};
use tokio::process::Command;
use tokio::task::JoinSet;

use super::{prompt_confirm, render_report};

#[derive(Debug, Clone)]
pub struct UpdateOptions {
    pub dry_run: bool,
    pub only: Option<String>,
    pub skip: Option<String>,
    pub yes: bool,
    pub history: Option<usize>,
    pub json: bool,
}

fn count_pnpm_outdated_json(raw: &str) -> Option<usize> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    val.as_object().map(serde_json::Map::len)
}

fn has_outdated_cocoapods(raw: &str) -> bool {
    raw.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "cocoapods" || trimmed.starts_with("cocoapods ")
    })
}

fn count_skill_lock_entries(raw: &str) -> Result<usize> {
    let val: serde_json::Value = serde_json::from_str(raw)?;
    if let Some(skills) = val.get("skills") {
        if let Some(obj) = skills.as_object() {
            return Ok(obj.len());
        }
        if let Some(arr) = skills.as_array() {
            return Ok(arr.len());
        }
    }
    if let Some(obj) = val.as_object() {
        return Ok(obj.len());
    }
    if let Some(arr) = val.as_array() {
        return Ok(arr.len());
    }
    Ok(0)
}

async fn check_command_lines(
    section: UpdateSection,
    bin: &str,
    args: &[&str],
    remediation: &str,
    allow_nonzero_with_stdout: bool,
) -> DiagnosticItem {
    if which::which(bin).is_err() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: format!("'{bin}' not found on PATH"),
            remediation: None,
        };
    }

    match Command::new(bin).args(args).output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let lines: Vec<&str> = stdout
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();

            let failed = !out.status.success() && (!allow_nonzero_with_stdout || lines.is_empty());
            if failed {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if lines.is_empty() && stderr.is_empty() && allow_nonzero_with_stdout {
                    return DiagnosticItem {
                        id: section.id().into(),
                        label: section.label().into(),
                        status: CheckStatus::Ok,
                        message: "up to date".into(),
                        remediation: None,
                    };
                }
                return DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Error,
                    message: if stderr.is_empty() {
                        format!("'{bin}' exited with {}", out.status)
                    } else {
                        stderr
                    },
                    remediation: None,
                };
            }

            if lines.is_empty() {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Ok,
                    message: "up to date".into(),
                    remediation: None,
                }
            } else {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Warn,
                    message: format!("{} update(s) available", lines.len()),
                    remediation: Some(remediation.into()),
                }
            }
        }
        Err(e) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("failed to run '{bin}': {e}"),
            remediation: None,
        },
    }
}

async fn check_vscode() -> DiagnosticItem {
    let section = UpdateSection::Vscode;
    if which::which("code").is_err() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: "'code' not found on PATH".into(),
            remediation: None,
        };
    }

    match Command::new("code").arg("--list-extensions").output().await {
        Ok(out) if out.status.success() => {
            let count = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count();
            if count == 0 {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Ok,
                    message: "no extensions installed".into(),
                    remediation: None,
                }
            } else {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Warn,
                    message: format!("{count} extension(s) installed (ready to update)"),
                    remediation: Some("code --update-extensions".into()),
                }
            }
        }
        Ok(out) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("'code --list-extensions' exited with {}", out.status),
            remediation: None,
        },
        Err(e) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("failed to run 'code': {e}"),
            remediation: None,
        },
    }
}

fn check_skills() -> DiagnosticItem {
    let section = UpdateSection::Skills;
    let lock_path = expand_tilde("~/.agents/.skill-lock.json");
    if !lock_path.is_file() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: "~/.agents/.skill-lock.json not found".into(),
            remediation: None,
        };
    }

    match fs::read_to_string(&lock_path)
        .map_err(anyhow::Error::from)
        .and_then(|raw| count_skill_lock_entries(&raw))
    {
        Ok(0) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Ok,
            message: "0 tracked skills".into(),
            remediation: None,
        },
        Ok(count) => {
            let has_runner = which::which("skills").is_ok() || which::which("npx").is_ok();
            if has_runner {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Warn,
                    message: format!("{count} tracked skill(s) (ready to update)"),
                    remediation: Some("npx --yes skills update -g".into()),
                }
            } else {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Skipped,
                    message: format!("{count} tracked skill(s), but 'skills'/'npx' not on PATH"),
                    remediation: None,
                }
            }
        }
        Err(err) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("failed to parse ~/.agents/.skill-lock.json: {err}"),
            remediation: None,
        },
    }
}

async fn check_pnpm() -> DiagnosticItem {
    let section = UpdateSection::Pnpm;
    if which::which("pnpm").is_err() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: "'pnpm' not found on PATH".into(),
            remediation: None,
        };
    }

    match Command::new("pnpm")
        .args(["outdated", "-g", "--format", "json"])
        .output()
        .await
    {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(count) = count_pnpm_outdated_json(&stdout) {
                if count == 0 {
                    DiagnosticItem {
                        id: section.id().into(),
                        label: section.label().into(),
                        status: CheckStatus::Ok,
                        message: "up to date".into(),
                        remediation: None,
                    }
                } else {
                    DiagnosticItem {
                        id: section.id().into(),
                        label: section.label().into(),
                        status: CheckStatus::Warn,
                        message: format!("{count} update(s) available"),
                        remediation: Some("pnpm update -g".into()),
                    }
                }
            } else if out.status.success() {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Ok,
                    message: "up to date".into(),
                    remediation: None,
                }
            } else {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Error,
                    message: if stderr.is_empty() {
                        format!("'pnpm outdated -g' exited with {}", out.status)
                    } else {
                        stderr
                    },
                    remediation: None,
                }
            }
        }
        Err(e) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("failed to run 'pnpm': {e}"),
            remediation: None,
        },
    }
}

async fn check_pods() -> DiagnosticItem {
    let section = UpdateSection::Pods;
    if which::which("pod").is_err() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: "'pod' not found on PATH".into(),
            remediation: None,
        };
    }
    if which::which("gem").is_err() {
        return DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Skipped,
            message: "'gem' not found on PATH".into(),
            remediation: None,
        };
    }

    match Command::new("gem").arg("outdated").output().await {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if has_outdated_cocoapods(&stdout) {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Warn,
                    message: "cocoapods update available".into(),
                    remediation: Some("gem update cocoapods".into()),
                }
            } else {
                DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Ok,
                    message: "up to date".into(),
                    remediation: None,
                }
            }
        }
        Ok(out) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("'gem outdated' exited with {}", out.status),
            remediation: None,
        },
        Err(e) => DiagnosticItem {
            id: section.id().into(),
            label: section.label().into(),
            status: CheckStatus::Error,
            message: format!("failed to run 'gem': {e}"),
            remediation: None,
        },
    }
}

async fn check_section(section: UpdateSection) -> DiagnosticItem {
    match section {
        UpdateSection::BrewFormulae => {
            check_command_lines(
                section,
                "brew",
                &["outdated", "--formula", "--quiet"],
                "brew upgrade --formula --yes",
                false,
            )
            .await
        }
        UpdateSection::BrewCasks => {
            check_command_lines(
                section,
                "brew",
                &["outdated", "--cask", "--quiet"],
                "brew upgrade --cask --yes",
                false,
            )
            .await
        }
        UpdateSection::Mise => {
            check_command_lines(section, "mise", &["outdated"], "mise upgrade --yes", false).await
        }
        UpdateSection::Npm => {
            check_command_lines(
                section,
                "npm",
                &["outdated", "-g", "--depth=0", "--parseable"],
                "npm update -g",
                true,
            )
            .await
        }
        UpdateSection::Pnpm => check_pnpm().await,
        UpdateSection::Pods => check_pods().await,
        UpdateSection::Vscode => check_vscode().await,
        UpdateSection::Skills => check_skills(),
    }
}

/// Run parallel update checks for `sections` and return a standardized [`ModuleReport`].
pub async fn check_report(platform: &PlatformInfo, sections: &[UpdateSection]) -> ModuleReport {
    let mut set = JoinSet::new();
    for (idx, &section) in sections.iter().enumerate() {
        set.spawn(async move { (idx, check_section(section).await) });
    }

    let mut ordered: Vec<(usize, DiagnosticItem)> = Vec::with_capacity(sections.len());
    while let Some(joined) = set.join_next().await {
        if let Ok(item) = joined {
            ordered.push(item);
        }
    }
    ordered.sort_by_key(|(idx, _)| *idx);

    ModuleReport {
        module: "update".into(),
        dry_run: true,
        platform: platform.clone(),
        items: ordered.into_iter().map(|(_, item)| item).collect(),
    }
}

fn apply_command_for(section: UpdateSection) -> (&'static str, &'static [&'static str]) {
    match section {
        UpdateSection::BrewFormulae => ("brew", &["upgrade", "--formula", "--yes"]),
        UpdateSection::BrewCasks => ("brew", &["upgrade", "--cask", "--yes"]),
        UpdateSection::Mise => ("mise", &["upgrade", "--yes"]),
        UpdateSection::Npm => ("npm", &["update", "-g"]),
        UpdateSection::Pnpm => ("pnpm", &["update", "-g"]),
        UpdateSection::Pods => ("gem", &["update", "cocoapods"]),
        UpdateSection::Vscode => ("code", &["--update-extensions"]),
        UpdateSection::Skills => {
            if which::which("skills").is_ok() {
                ("skills", &["update", "-g"])
            } else {
                ("npx", &["--yes", "skills", "update", "-g"])
            }
        }
    }
}

async fn run_command(bin: &str, args: &[&str], capture: bool) -> Result<()> {
    if which::which(bin).is_err() {
        bail!("'{bin}' not found on PATH");
    }
    if capture {
        let out = Command::new(bin).args(args).output().await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            bail!(
                "command `{bin} {}` exited with {}{}",
                args.join(" "),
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
            bail!("command `{bin} {}` exited with {status}", args.join(" "));
        }
    }
    Ok(())
}

async fn refresh_starship_cache() -> Option<DiagnosticItem> {
    if which::which("starship").is_err() {
        return None;
    }
    let cache_path = expand_tilde("~/.cache/starship/init.zsh");
    let out = match Command::new("starship")
        .args(["init", "zsh"])
        .output()
        .await
    {
        Ok(out) if out.status.success() => out,
        Ok(out) => {
            return Some(DiagnosticItem {
                id: "starship-cache".into(),
                label: "Starship Cache Refresh".into(),
                status: CheckStatus::Warn,
                message: format!("starship init zsh exited with {}", out.status),
                remediation: None,
            });
        }
        Err(err) => {
            return Some(DiagnosticItem {
                id: "starship-cache".into(),
                label: "Starship Cache Refresh".into(),
                status: CheckStatus::Warn,
                message: format!("failed to run starship: {err}"),
                remediation: None,
            });
        }
    };

    if let Some(parent) = cache_path.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        return Some(DiagnosticItem {
            id: "starship-cache".into(),
            label: "Starship Cache Refresh".into(),
            status: CheckStatus::Warn,
            message: format!("failed to create cache dir: {err}"),
            remediation: None,
        });
    }

    match fs::write(&cache_path, &out.stdout) {
        Ok(()) => Some(DiagnosticItem {
            id: "starship-cache".into(),
            label: "Starship Cache Refresh".into(),
            status: CheckStatus::Ok,
            message: format!("refreshed {}", cache_path.display()),
            remediation: None,
        }),
        Err(err) => Some(DiagnosticItem {
            id: "starship-cache".into(),
            label: "Starship Cache Refresh".into(),
            status: CheckStatus::Warn,
            message: format!("failed to write {}: {err}", cache_path.display()),
            remediation: None,
        }),
    }
}

/// Display recent update history from `~/.local/state/kayra/history.log`.
pub fn run_history(platform: &PlatformInfo, limit: usize, json: bool) -> Result<()> {
    let path = default_history_path();
    let entries = read_recent(&path, limit)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }

    let items = if entries.is_empty() {
        vec![DiagnosticItem {
            id: "history".into(),
            label: "Update History".into(),
            status: CheckStatus::Skipped,
            message: format!("no entries yet ({})", path.display()),
            remediation: Some("run `kayra update --apply` to record history".into()),
        }]
    } else {
        entries
            .into_iter()
            .map(|e| DiagnosticItem {
                id: e.timestamp,
                label: e.action,
                status: match e.status.as_str() {
                    "ok" => CheckStatus::Ok,
                    "partial_failure" | "error" => CheckStatus::Error,
                    _ => CheckStatus::Warn,
                },
                message: e.details,
                remediation: None,
            })
            .collect()
    };

    let report = ModuleReport {
        module: "update:history".into(),
        dry_run: true,
        platform: platform.clone(),
        items,
    };
    render_report(&report, false)
}

pub async fn run(platform: &PlatformInfo, opts: UpdateOptions) -> Result<()> {
    if let Some(limit) = opts.history {
        return run_history(platform, limit, opts.json);
    }

    let sections = resolve_sections(opts.only.as_deref(), opts.skip.as_deref())?;
    let check = check_report(platform, &sections).await;

    if opts.dry_run {
        return render_report(&check, opts.json);
    }

    let mut result_items = Vec::with_capacity(check.items.len() + 1);
    let mut summary_parts = Vec::new();
    let mut failed_count = 0_usize;

    for (section, item) in sections.into_iter().zip(check.items) {
        if item.status != CheckStatus::Warn {
            summary_parts.push(format!("{}:noop", section.id()));
            result_items.push(item);
            continue;
        }

        let proceed = if opts.yes || opts.json {
            true
        } else {
            println!("  ! [{}] {}: {}", item.id, item.label, item.message);
            prompt_confirm(&format!("Update {}?", section.label()))?
        };

        if !proceed {
            summary_parts.push(format!("{}:skipped", section.id()));
            result_items.push(DiagnosticItem {
                id: section.id().into(),
                label: section.label().into(),
                status: CheckStatus::Skipped,
                message: "declined by user".into(),
                remediation: item.remediation,
            });
            continue;
        }

        let (bin, args) = apply_command_for(section);
        if !opts.json {
            println!(
                "==> Updating {} (`{bin} {}`)",
                section.label(),
                args.join(" ")
            );
        }
        match run_command(bin, args, opts.json).await {
            Ok(()) => {
                summary_parts.push(format!("{}:ok", section.id()));
                result_items.push(DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Ok,
                    message: "updated".into(),
                    remediation: None,
                });
            }
            Err(err) => {
                failed_count += 1;
                summary_parts.push(format!("{}:failed", section.id()));
                result_items.push(DiagnosticItem {
                    id: section.id().into(),
                    label: section.label().into(),
                    status: CheckStatus::Error,
                    message: err.to_string(),
                    remediation: item.remediation,
                });
            }
        }
    }

    if let Some(starship_item) = refresh_starship_cache().await {
        result_items.push(starship_item);
    }

    let history_status = if failed_count == 0 {
        "ok"
    } else {
        "partial_failure"
    };
    let entry = HistoryEntry::now("update", history_status, summary_parts.join(", "));
    let _ = append_entry(&default_history_path(), &entry);

    let report = ModuleReport {
        module: "update".into(),
        dry_run: false,
        platform: platform.clone(),
        items: result_items,
    };
    render_report(&report, opts.json)?;

    if failed_count > 0 {
        bail!("{failed_count} update section(s) failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_skill_lock_formats() {
        assert_eq!(
            count_skill_lock_entries(r#"{"skills":{"a":{},"b":{}}}"#).expect("object"),
            2
        );
        assert_eq!(
            count_skill_lock_entries(r#"{"skills":["a","b","c"]}"#).expect("array"),
            3
        );
    }

    #[test]
    fn filters_cocoapods_from_gem_outdated_output() {
        let sample = "activesupport (7.1.0 < 8.0.0)\ncocoapods-core (1.15.0 < 1.16.0)\n";
        assert!(!has_outdated_cocoapods(sample));

        let with_pods = "activesupport (7.1.0 < 8.0.0)\ncocoapods (1.15.2 < 1.16.2)\n";
        assert!(has_outdated_cocoapods(with_pods));
    }

    #[test]
    fn counts_pnpm_outdated_json_keys() {
        assert_eq!(count_pnpm_outdated_json(""), Some(0));
        assert_eq!(count_pnpm_outdated_json("{}"), Some(0));
        assert_eq!(
            count_pnpm_outdated_json(r#"{"pkg-a":{"current":"1.0"},"pkg-b":{"current":"2.0"}}"#),
            Some(2)
        );
    }
}
