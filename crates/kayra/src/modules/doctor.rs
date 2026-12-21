use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::Result;
use otuken_core::fs_utils::expand_tilde;
use otuken_core::history::{HistoryEntry, append_entry, default_history_path};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, PlatformKind};

use super::render_report;

const MACOS_GUI_SHIM_TOOLS: [&str; 5] = ["node", "npm", "npx", "pnpm", "pod"];

/// Safely create a symlink `link -> target` without overwriting an existing non-symlink file.
#[cfg(unix)]
fn safe_create_symlink(target: &Path, link: &Path) -> std::io::Result<bool> {
    if let Ok(meta) = fs::symlink_metadata(link) {
        if !meta.file_type().is_symlink() {
            return Ok(false);
        }
        if link.exists() {
            return Ok(false);
        }
        // Broken symlink: safe to replace.
        fs::remove_file(link)?;
    }
    std::os::unix::fs::symlink(target, link)?;
    Ok(true)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn safe_create_symlink(_target: &Path, _link: &Path) -> std::io::Result<bool> {
    Ok(false)
}

fn check_macos_gui_shims(fix: bool) -> DiagnosticItem {
    let shims_dir = expand_tilde("~/.local/share/mise/shims");
    let mut missing = Vec::new();
    let mut fixed = Vec::new();
    let mut manual = Vec::new();

    for tool in MACOS_GUI_SHIM_TOOLS {
        let link = Path::new("/opt/homebrew/bin").join(tool);
        if link.exists() {
            continue;
        }
        let shim = shims_dir.join(tool);
        if fix && shim.exists() {
            match safe_create_symlink(&shim, &link) {
                Ok(true) => fixed.push(tool),
                Ok(false) => missing.push(tool),
                Err(_) => {
                    missing.push(tool);
                    manual.push(format!("ln -sfn {} {}", shim.display(), link.display()));
                }
            }
        } else {
            missing.push(tool);
        }
    }

    if missing.is_empty() {
        let msg = if fixed.is_empty() {
            "all mise shims present in /opt/homebrew/bin".into()
        } else {
            format!("repaired shims: {}", fixed.join(", "))
        };
        DiagnosticItem {
            id: "macos-gui-shims".into(),
            label: "macOS GUI Shim Symlinks".into(),
            status: CheckStatus::Ok,
            message: msg,
            remediation: None,
        }
    } else {
        let fix_hint = if manual.is_empty() {
            "kayra doctor --fix".into()
        } else {
            manual.join(" && ")
        };
        DiagnosticItem {
            id: "macos-gui-shims".into(),
            label: "macOS GUI Shim Symlinks".into(),
            status: CheckStatus::Warn,
            message: format!("missing shims: {}", missing.join(", ")),
            remediation: Some(fix_hint),
        }
    }
}

fn check_macos_system_java() -> DiagnosticItem {
    let jvm_dir = Path::new("/Library/Java/JavaVirtualMachines");
    let has_system_jvm = fs::read_dir(jvm_dir).is_ok_and(|mut entries| entries.any(|e| e.is_ok()));

    let mise_java = if which::which("mise").is_ok() {
        Command::new("mise")
            .args(["where", "java"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    match (has_system_jvm, mise_java) {
        (true, _) => DiagnosticItem {
            id: "macos-system-java".into(),
            label: "macOS System Java Symlink".into(),
            status: CheckStatus::Ok,
            message: "/Library/Java/JavaVirtualMachines populated".into(),
            remediation: None,
        },
        (false, Some(path)) => DiagnosticItem {
            id: "macos-system-java".into(),
            label: "macOS System Java Symlink".into(),
            status: CheckStatus::Warn,
            message: format!(
                "mise JDK installed ({path}) but not linked into /Library/Java/JavaVirtualMachines"
            ),
            remediation: Some(format!(
                "sudo ln -sfn {path} /Library/Java/JavaVirtualMachines/mise-jdk.jdk"
            )),
        },
        (false, None) => DiagnosticItem {
            id: "macos-system-java".into(),
            label: "macOS System Java Symlink".into(),
            status: CheckStatus::Skipped,
            message: "no mise JDK detected".into(),
            remediation: None,
        },
    }
}

fn check_starship_cache(fix: bool) -> Option<DiagnosticItem> {
    if which::which("starship").is_err() {
        return None;
    }
    let cache = expand_tilde("~/.cache/starship/init.zsh");
    if cache.is_file() {
        return Some(DiagnosticItem {
            id: "starship-cache".into(),
            label: "Starship Shell Cache".into(),
            status: CheckStatus::Ok,
            message: cache.display().to_string(),
            remediation: None,
        });
    }

    if fix
        && let Ok(out) = Command::new("starship").args(["init", "zsh"]).output()
        && out.status.success()
        && cache
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&cache, &out.stdout))
            .is_ok()
    {
        return Some(DiagnosticItem {
            id: "starship-cache".into(),
            label: "Starship Shell Cache".into(),
            status: CheckStatus::Ok,
            message: format!("regenerated {}", cache.display()),
            remediation: None,
        });
    }

    Some(DiagnosticItem {
        id: "starship-cache".into(),
        label: "Starship Shell Cache".into(),
        status: CheckStatus::Warn,
        message: "cached init file not found".into(),
        remediation: Some("kayra doctor --fix".into()),
    })
}

fn check_container_runtime(platform: PlatformKind) -> DiagnosticItem {
    let has_podman = which::which("podman").is_ok();
    let has_docker = which::which("docker").is_ok();

    if !has_podman && !has_docker {
        return DiagnosticItem {
            id: "container-runtime".into(),
            label: "Container Runtime".into(),
            status: CheckStatus::Skipped,
            message: "neither 'podman' nor 'docker' found on PATH".into(),
            remediation: None,
        };
    }

    if has_podman
        && platform == PlatformKind::MacOs
        && let Ok(out) = Command::new("podman").args(["machine", "inspect"]).output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.contains("\"/Volumes\"") || stdout.contains(":/Volumes") {
            return DiagnosticItem {
                id: "container-runtime".into(),
                label: "Container Runtime (Podman virtiofs)".into(),
                status: CheckStatus::Warn,
                message: "Podman machine mounts /Volumes (risk of circular virtiofs stalls)".into(),
                remediation: Some(
                    "recreate Podman machine without mounting /Volumes broadly".into(),
                ),
            };
        }
    }

    let found: Vec<&str> = [
        has_podman.then_some("podman"),
        has_docker.then_some("docker"),
    ]
    .into_iter()
    .flatten()
    .collect();
    DiagnosticItem {
        id: "container-runtime".into(),
        label: "Container Runtime".into(),
        status: CheckStatus::Ok,
        message: format!("available: {}", found.join(", ")),
        remediation: None,
    }
}

/// Run environment health checks (and optional safe `--fix` remediations) and return a [`ModuleReport`].
#[must_use]
pub fn build_report(platform: &PlatformInfo, fix: bool) -> ModuleReport {
    let mut items = Vec::new();

    for (id, bin) in [
        ("tool-git", "git"),
        ("tool-mise", "mise"),
        ("tool-code", "code"),
    ] {
        let (status, message) = match which::which(bin) {
            Ok(path) => (CheckStatus::Ok, path.display().to_string()),
            Err(_) => (CheckStatus::Skipped, format!("'{bin}' not found on PATH")),
        };
        items.push(DiagnosticItem {
            id: id.into(),
            label: format!("CLI: {bin}"),
            status,
            message,
            remediation: None,
        });
    }

    if platform.os == PlatformKind::MacOs {
        items.push(check_macos_gui_shims(fix));
        items.push(check_macos_system_java());
    }

    if let Some(starship) = check_starship_cache(fix) {
        items.push(starship);
    }

    items.push(check_container_runtime(platform.os));

    ModuleReport {
        module: "doctor".into(),
        dry_run: !fix,
        platform: platform.clone(),
        items,
    }
}

pub fn run(platform: &PlatformInfo, fix: bool, json: bool) -> Result<()> {
    let report = build_report(platform, fix);
    if fix {
        let entry = HistoryEntry::now(
            "doctor:fix",
            if report.has_errors() { "error" } else { "ok" },
            format!("warnings={}", report.warning_count()),
        );
        let _ = append_entry(&default_history_path(), &entry);
    }
    render_report(&report, json)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn safe_create_symlink_never_overwrites_real_file() {
        let tmp = std::env::temp_dir().join(format!("kayra-doctor-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("create tmp");

        let target = tmp.join("shim-node");
        fs::write(&target, b"#!/bin/sh\n").expect("write target");

        let real_bin = tmp.join("real-node");
        fs::write(&real_bin, b"real binary").expect("write real bin");

        // Must NOT overwrite an existing regular file.
        assert!(!safe_create_symlink(&target, &real_bin).expect("should not error"));
        assert_eq!(fs::read_to_string(&real_bin).expect("read"), "real binary");

        // Must create symlink when destination does not exist.
        let new_link = tmp.join("new-node");
        assert!(safe_create_symlink(&target, &new_link).expect("should create symlink"));
        assert!(
            new_link
                .symlink_metadata()
                .expect("meta")
                .file_type()
                .is_symlink()
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
