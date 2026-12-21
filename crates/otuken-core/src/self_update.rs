use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/otuken-labs/kayra/releases/latest";
const RELEASES_FALLBACK_URL: &str = "https://github.com/otuken-labs/kayra/releases/latest";

/// Detected installation method for Kayra on this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallMethod {
    Homebrew,
    Standalone,
}

impl InstallMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Homebrew => "homebrew",
            Self::Standalone => "standalone",
        }
    }
}

/// Result of checking GitHub Releases for a newer Kayra version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseCheck {
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub update_available: bool,
    pub install_method: InstallMethod,
}

#[derive(Debug, Deserialize)]
struct GithubReleasePayload {
    tag_name: String,
    #[serde(default)]
    html_url: Option<String>,
}

/// Parse a `vX.Y.Z` or `X.Y.Z` `SemVer` string into `(major, minor, patch)`.
#[must_use]
pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw.trim().trim_start_matches('v');
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` when `latest` is strictly greater than `current`.
#[must_use]
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Detect whether `kayra` is currently managed by Homebrew.
#[must_use]
pub fn detect_install_method() -> InstallMethod {
    if let Ok(exe) = std::env::current_exe() {
        let s = exe.to_string_lossy();
        if s.contains("/Cellar/kayra/") || s.contains("/Caskroom/kayra") {
            return InstallMethod::Homebrew;
        }
    }
    if let Ok(out) = Command::new("brew")
        .args(["list", "--formula", "kayra"])
        .output()
        && out.status.success()
    {
        return InstallMethod::Homebrew;
    }
    InstallMethod::Standalone
}

fn parse_release_json(
    bytes: &[u8],
    current_version: &str,
    install_method: InstallMethod,
) -> Result<ReleaseCheck> {
    let payload: GithubReleasePayload =
        serde_json::from_slice(bytes).context("failed to parse GitHub Releases API response")?;
    let latest_version = payload.tag_name.trim().trim_start_matches('v').to_string();
    let current = current_version.trim().trim_start_matches('v').to_string();
    let release_url = payload
        .html_url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| RELEASES_FALLBACK_URL.to_string());
    let update_available = is_newer_version(&current, &latest_version);

    Ok(ReleaseCheck {
        current_version: current,
        latest_version,
        release_url,
        update_available,
        install_method,
    })
}

/// Query GitHub `releases/latest` using the system `curl` binary (inherits macOS Keychain TLS).
pub fn check_latest_release(current_version: &str) -> Result<ReleaseCheck> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "6",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: kayra-self-update",
            LATEST_RELEASE_API,
        ])
        .output()
        .context("failed to execute `curl` to check GitHub Releases")?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!(
            "failed to check latest Kayra release ({}{})",
            out.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        );
    }

    parse_release_json(&out.stdout, current_version, detect_install_method())
}

/// Open `url` in the default macOS browser.
pub fn open_release_page(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(url)
            .status()
            .with_context(|| format!("failed to open {url}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_cleanly() {
        assert!(is_newer_version("0.1.0", "v0.2.0"));
        assert!(is_newer_version("0.2.0", "0.2.1"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.2.0", "v0.2.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
    }

    #[test]
    fn parses_github_release_payload() {
        let json = br#"{"tag_name":"v0.2.0","html_url":"https://github.com/otuken-labs/kayra/releases/tag/v0.2.0"}"#;
        let check = parse_release_json(json, "0.1.0", InstallMethod::Homebrew).expect("parse");
        assert_eq!(check.current_version, "0.1.0");
        assert_eq!(check.latest_version, "0.2.0");
        assert!(check.update_available);
        assert_eq!(check.install_method, InstallMethod::Homebrew);
    }
}
