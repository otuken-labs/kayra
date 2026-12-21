use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::fs_utils::sha256_file;
use crate::history::utc_timestamp_now;

/// Recorded symbolic link preserved in `symlinks.json` instead of dereferencing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymlinkRecord {
    pub relative_path: String,
    pub target: String,
}

/// Summary of a completed `kayra backup --apply` snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotResult {
    pub snapshot_dir: PathBuf,
    pub files_copied: usize,
    pub symlinks_recorded: usize,
    pub checksums_written: usize,
    pub total_bytes: u64,
}

/// Result of verifying a snapshot's `SHA256SUMS` file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyResult {
    pub snapshot_dir: PathBuf,
    pub verified_count: usize,
    pub missing: Vec<String>,
    pub mismatched: Vec<String>,
}

impl VerifyResult {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.missing.is_empty() && self.mismatched.is_empty()
    }
}

fn normalize_relative_label(raw: &str) -> String {
    let trimmed = raw
        .trim_start_matches("~/")
        .trim_start_matches('/')
        .replace('\\', "/");
    if trimmed.is_empty() {
        "root".into()
    } else {
        trimmed
    }
}

fn to_slash_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn copy_target_into_snapshot(
    label: &str,
    src: &Path,
    snapshot_dir: &Path,
    symlinks: &mut Vec<SymlinkRecord>,
    files_copied: &mut usize,
    total_bytes: &mut u64,
) -> Result<()> {
    let Ok(meta) = fs::symlink_metadata(src) else {
        return Ok(());
    };
    let rel_base = PathBuf::from("files").join(normalize_relative_label(label));

    if meta.file_type().is_symlink() {
        let link_target = fs::read_link(src)
            .with_context(|| format!("failed to read symlink {}", src.display()))?;
        symlinks.push(SymlinkRecord {
            relative_path: to_slash_path(&rel_base),
            target: link_target.display().to_string(),
        });
        return Ok(());
    }

    if meta.file_type().is_file() {
        let dst = snapshot_dir.join(&rel_base);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        let copied = fs::copy(src, &dst)
            .with_context(|| format!("failed to copy {} -> {}", src.display(), dst.display()))?;
        *files_copied += 1;
        *total_bytes = total_bytes.saturating_add(copied);
        return Ok(());
    }

    if meta.file_type().is_dir() {
        for entry in WalkDir::new(src).follow_links(false) {
            let Ok(entry) = entry else {
                continue;
            };
            let Ok(rel) = entry.path().strip_prefix(src) else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            let entry_rel = rel_base.join(rel);
            if entry.file_type().is_symlink() {
                if let Ok(link_target) = fs::read_link(entry.path()) {
                    symlinks.push(SymlinkRecord {
                        relative_path: to_slash_path(&entry_rel),
                        target: link_target.display().to_string(),
                    });
                }
            } else if entry.file_type().is_file() {
                let dst = snapshot_dir.join(&entry_rel);
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)?;
                }
                let copied = fs::copy(entry.path(), &dst).with_context(|| {
                    format!(
                        "failed to copy {} -> {}",
                        entry.path().display(),
                        dst.display()
                    )
                })?;
                *files_copied += 1;
                *total_bytes = total_bytes.saturating_add(copied);
            }
        }
    }
    Ok(())
}

/// Create a timestamped, SHA-256 verified snapshot under `output_root/kayra-backup-<timestamp>/`.
///
/// Regular files are copied under `files/`, symlinks are recorded in `symlinks.json` (never
/// dereferenced or hashed), optional `extra_files` (such as toolchain inventories) are written
/// directly under the snapshot root, and `SHA256SUMS` is generated across all regular files.
pub fn create_snapshot(
    targets: &[(String, PathBuf)],
    output_root: &Path,
    extra_files: &[(&str, String)],
) -> Result<SnapshotResult> {
    let ts = utc_timestamp_now().replace([':', '-'], "");
    let snapshot_dir = output_root.join(format!("kayra-backup-{ts}"));
    fs::create_dir_all(&snapshot_dir).with_context(|| {
        format!(
            "failed to create snapshot directory {}",
            snapshot_dir.display()
        )
    })?;

    let mut files_copied = 0_usize;
    let mut total_bytes = 0_u64;
    let mut symlinks = Vec::new();

    for (label, src) in targets {
        copy_target_into_snapshot(
            label,
            src,
            &snapshot_dir,
            &mut symlinks,
            &mut files_copied,
            &mut total_bytes,
        )?;
    }

    for (rel_path, content) in extra_files {
        let dst = snapshot_dir.join(rel_path);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dst, content.as_bytes())
            .with_context(|| format!("failed to write inventory file {}", dst.display()))?;
        files_copied += 1;
        total_bytes = total_bytes.saturating_add(content.len() as u64);
    }

    symlinks.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    let symlinks_path = snapshot_dir.join("symlinks.json");
    fs::write(&symlinks_path, serde_json::to_string_pretty(&symlinks)?)
        .with_context(|| format!("failed to write {}", symlinks_path.display()))?;

    let mut hash_paths: Vec<PathBuf> = WalkDir::new(&snapshot_dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            e.path()
                .strip_prefix(&snapshot_dir)
                .ok()
                .map(Path::to_path_buf)
        })
        .filter(|rel| rel != Path::new("SHA256SUMS"))
        .collect();
    hash_paths.sort();

    let mut sums = String::new();
    for rel in &hash_paths {
        let full = snapshot_dir.join(rel);
        let digest = sha256_file(&full)?;
        let _ = writeln!(sums, "{digest}  {}", to_slash_path(rel));
    }
    let sums_path = snapshot_dir.join("SHA256SUMS");
    fs::write(&sums_path, sums)
        .with_context(|| format!("failed to write {}", sums_path.display()))?;

    Ok(SnapshotResult {
        snapshot_dir,
        files_copied,
        symlinks_recorded: symlinks.len(),
        checksums_written: hash_paths.len(),
        total_bytes,
    })
}

/// Verify every file listed in `<snapshot_dir>/SHA256SUMS`.
pub fn verify_snapshot(snapshot_dir: &Path) -> Result<VerifyResult> {
    let sums_path = snapshot_dir.join("SHA256SUMS");
    if !sums_path.is_file() {
        bail!("SHA256SUMS not found in {}", snapshot_dir.display());
    }
    let content = fs::read_to_string(&sums_path)
        .with_context(|| format!("failed to read {}", sums_path.display()))?;

    let mut verified_count = 0_usize;
    let mut missing = Vec::new();
    let mut mismatched = Vec::new();

    for line in content.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((expected, rel)) = line.split_once("  ") else {
            bail!("malformed SHA256SUMS line: {line}");
        };
        let target = snapshot_dir.join(rel);
        if !target.is_file() {
            missing.push(rel.to_string());
            continue;
        }
        let actual = sha256_file(&target)?;
        if actual.eq_ignore_ascii_case(expected) {
            verified_count += 1;
        } else {
            mismatched.push(rel.to_string());
        }
    }

    Ok(VerifyResult {
        snapshot_dir: snapshot_dir.to_path_buf(),
        verified_count,
        missing,
        mismatched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_verifies_snapshot_with_symlinks_and_detects_tampering() {
        let tmp = std::env::temp_dir().join(format!("kayra-backup-test-{}", std::process::id()));
        let src_dir = tmp.join("src");
        let out_dir = tmp.join("out");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(src_dir.join("nested")).expect("create src");
        fs::write(src_dir.join("zshrc"), b"export PATH=$PATH\n").expect("write zshrc");
        fs::write(src_dir.join("nested/config.toml"), b"theme = 'dark'\n").expect("write cfg");

        #[cfg(unix)]
        std::os::unix::fs::symlink("/opt/homebrew/bin/node", src_dir.join("nested/node-link"))
            .expect("create symlink");

        let targets = vec![
            ("~/.zshrc".to_string(), src_dir.join("zshrc")),
            ("~/.config/app".to_string(), src_dir.join("nested")),
        ];
        let extra = vec![("inventory/mise-ls.txt", "node 24.0.0\n".to_string())];

        let snap = create_snapshot(&targets, &out_dir, &extra).expect("snapshot should succeed");
        assert!(snap.snapshot_dir.join("SHA256SUMS").is_file());
        assert!(snap.snapshot_dir.join("symlinks.json").is_file());
        assert_eq!(snap.files_copied, 3);
        #[cfg(unix)]
        assert_eq!(snap.symlinks_recorded, 1);

        let verify_ok = verify_snapshot(&snap.snapshot_dir).expect("verify should succeed");
        assert!(verify_ok.is_ok());
        assert_eq!(verify_ok.verified_count, snap.checksums_written);

        // Tamper with one file and delete another to confirm detection
        fs::write(snap.snapshot_dir.join("files/.zshrc"), b"tampered\n").expect("tamper");
        fs::remove_file(snap.snapshot_dir.join("inventory/mise-ls.txt")).expect("remove");

        let verify_bad = verify_snapshot(&snap.snapshot_dir).expect("verify should run");
        assert!(!verify_bad.is_ok());
        assert_eq!(verify_bad.mismatched, vec!["files/.zshrc"]);
        assert_eq!(verify_bad.missing, vec!["inventory/mise-ls.txt"]);

        let _ = fs::remove_dir_all(&tmp);
    }
}
