mod modules;
mod tui_host;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use otuken_alaz::CleanProfile;
use otuken_core::fs_utils::ensure_valid_cwd;
use otuken_core::platform;

use crate::modules::clean::CleanOptions;
use crate::modules::setup::SetupOptions;
use crate::modules::tweaks::{TweaksMode, TweaksOptions};
use crate::modules::update::UpdateOptions;
use crate::tui_host::KayraTuiHost;

/// Kayra — Cross-platform developer environment toolbox & maintenance hub.
#[derive(Debug, Parser)]
#[command(name = "kayra", version, about, long_about = None)]
struct Cli {
    /// Emit machine-readable JSON output for automation, CI, or GUI clients.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CleanProfileArg {
    Safe,
    Developer,
    Deep,
}

impl From<CleanProfileArg> for CleanProfile {
    fn from(value: CleanProfileArg) -> Self {
        match value {
            CleanProfileArg::Safe => Self::Safe,
            CleanProfileArg::Developer => Self::Developer,
            CleanProfileArg::Deep => Self::Deep,
        }
    }
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect or apply declarative developer apps & presets (Ninite/WinUtil style).
    Setup {
        /// List available presets and catalog apps.
        #[arg(long)]
        list: bool,
        /// Preset ID to inspect or apply (e.g. minimal, web, mobile, systems).
        #[arg(long)]
        preset: Option<String>,
        /// Comma-separated app IDs from `catalog/apps.yaml` to install (e.g. ghostty,zed,ripgrep,node).
        #[arg(long, value_delimiter = ',')]
        apps: Vec<String>,
        /// Install app IDs from an exported selection YAML file (`~/.config/kayra/setup-selection.yaml`).
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Export currently installed (or `--apps` selected) app IDs to a YAML file.
        #[arg(long, value_name = "PATH")]
        export: Option<PathBuf>,
        /// Optional custom presets/apps YAML file.
        #[arg(long)]
        catalog: Option<PathBuf>,
        /// Preview actions without modifying the system (default unless --apply is passed).
        #[arg(long)]
        dry_run: bool,
        /// Execute installation steps for missing packages.
        #[arg(long)]
        apply: bool,
        /// Skip interactive confirmation prompts when applying.
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Run parallel update checks and upgrades across installed package & runtime managers.
    Update {
        /// Read-only check mode (default unless --apply is passed).
        #[arg(long)]
        check: bool,
        /// Apply available updates interactively per section (use --yes to skip prompts).
        #[arg(long)]
        apply: bool,
        /// Comma-separated list of sections to include (brew, brew-formulae, brew-casks, mise, npm, pnpm, pods, vscode, skills).
        #[arg(long)]
        only: Option<String>,
        /// Comma-separated list of sections to exclude.
        #[arg(long)]
        skip: Option<String>,
        /// Skip interactive per-section confirmation prompts during --apply.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Show the last N entries from ~/.local/state/kayra/history.log (default: 20).
        #[arg(long, num_args = 0..=1, default_missing_value = "20", value_name = "N")]
        history: Option<usize>,
    },
    /// Scan or clean developer caches using the Alaz whitelist-protected engine.
    Clean {
        /// Maximum risk profile to include.
        #[arg(long, value_enum, default_value_t = CleanProfileArg::Safe)]
        profile: CleanProfileArg,
        /// Optional custom clean-rules YAML file.
        #[arg(long)]
        rules: Option<PathBuf>,
        /// Comma-separated categories or rule IDs to include (e.g. ios, npm-cache).
        #[arg(long)]
        only: Option<String>,
        /// Comma-separated categories or rule IDs to exclude.
        #[arg(long)]
        skip: Option<String>,
        /// Copy matched files into a timestamped backup directory before deleting.
        #[arg(long, value_name = "DIR")]
        backup_to: Option<PathBuf>,
        /// Opt-in workspace root to scan for stale Cargo target/ directories.
        #[arg(long, value_name = "DIR")]
        rust_targets: Option<PathBuf>,
        /// Minimum age in days for stale Cargo target/ directories (default: 14).
        #[arg(long, default_value_t = 14)]
        min_age_days: u64,
        /// Opt-in inspection/pruning of dangling Podman/Docker images & build cache (never prunes volumes).
        #[arg(long)]
        containers: bool,
        /// Execute deletions instead of dry-run preview.
        #[arg(long)]
        apply: bool,
    },
    /// Run read-only environment health checks (shims, Java, shell cache, containers).
    Doctor {
        /// Attempt safe automatic fixes where supported (Phase 1+).
        #[arg(long)]
        fix: bool,
    },
    /// Preview, create, or verify a SHA-256 verified dotfiles & toolchain inventory snapshot.
    Backup {
        /// Destination directory for snapshot output (creates timestamped subfolder).
        #[arg(long)]
        output: Option<PathBuf>,
        /// Verify all SHA256SUMS entries in an existing snapshot directory.
        #[arg(long, value_name = "SNAPSHOT_DIR")]
        verify: Option<PathBuf>,
        /// Include SSH keys (explicit opt-in; handle backups with encryption).
        #[arg(long)]
        include_ssh: bool,
        /// Write files instead of dry-run preview.
        #[arg(long)]
        apply: bool,
    },
    /// Inspect, apply, or revert declarative OS tweaks and optional macOS Dock layouts.
    Tweaks {
        /// List available tweaks without reading current OS values.
        #[arg(long)]
        list: bool,
        /// Comma-separated categories or tweak IDs to include (e.g. developer, dock-autohide).
        #[arg(long)]
        only: Option<String>,
        /// Comma-separated categories or tweak IDs to exclude.
        #[arg(long)]
        skip: Option<String>,
        /// Optional custom tweaks YAML file.
        #[arg(long)]
        catalog: Option<PathBuf>,
        /// Optional user-supplied macOS Dock layout YAML file (explicit opt-in).
        #[arg(long)]
        dock: Option<PathBuf>,
        /// Apply pending tweaks (writes a lossless JSON backup before mutating).
        #[arg(long)]
        apply: bool,
        /// Revert tweaks from a previously saved backup JSON file.
        #[arg(long, value_name = "BACKUP")]
        revert: Option<PathBuf>,
        /// List saved tweak backups in ~/.local/state/kayra/.
        #[arg(long)]
        list_backups: bool,
    },
    /// Check for a newer Kayra release on GitHub or upgrade via Homebrew.
    SelfUpdate {
        /// Check only without modifying installation (default unless --apply is passed).
        #[arg(long)]
        check: bool,
        /// Run `brew upgrade otuken-labs/tap/kayra` (or open GitHub Releases for standalone installs).
        #[arg(long)]
        apply: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    ensure_valid_cwd();
    let cli = Cli::parse();
    let info = platform::detect();

    match cli.command {
        None => {
            let handle = tokio::runtime::Handle::current();
            let host = KayraTuiHost::new(info.clone(), handle);
            tokio::task::spawn_blocking(move || kayra_tui::run(info, &host)).await?
        }
        Some(command) => dispatch(command, &info, cli.json).await,
    }
}

#[allow(clippy::too_many_lines)]
async fn dispatch(
    command: Commands,
    info: &otuken_core::model::PlatformInfo,
    json: bool,
) -> Result<()> {
    match command {
        Commands::Setup {
            list,
            preset,
            apps,
            file,
            export,
            catalog,
            dry_run,
            apply,
            yes,
        } => {
            let effective_dry_run = dry_run || !apply;
            modules::setup::run(
                info,
                SetupOptions {
                    preset_id: if list { None } else { preset },
                    apps,
                    file,
                    export,
                    catalog_path: catalog,
                    dry_run: effective_dry_run,
                    yes,
                    json,
                },
            )
            .await
        }
        Commands::Update {
            check,
            apply,
            only,
            skip,
            yes,
            history,
        } => {
            modules::update::run(
                info,
                UpdateOptions {
                    dry_run: check || !apply,
                    only,
                    skip,
                    yes,
                    history,
                    json,
                },
            )
            .await
        }
        Commands::Clean {
            profile,
            rules,
            only,
            skip,
            backup_to,
            rust_targets,
            min_age_days,
            containers,
            apply,
        } => modules::clean::run(&CleanOptions {
            profile: profile.into(),
            rules_path: rules,
            only,
            skip,
            backup_to,
            rust_targets,
            min_age_days,
            containers,
            dry_run: !apply,
            json,
        }),
        Commands::Doctor { fix } => modules::doctor::run(info, fix, json),
        Commands::Backup {
            output,
            verify,
            include_ssh,
            apply,
        } => modules::backup::run(
            info,
            output.as_deref(),
            verify.as_deref(),
            include_ssh,
            !apply,
            json,
        ),
        Commands::Tweaks {
            list,
            only,
            skip,
            catalog,
            dock,
            apply,
            revert,
            list_backups,
        } => {
            let mode = resolve_tweaks_mode(list, list_backups, apply, revert, dock);
            modules::tweaks::run(
                info,
                &TweaksOptions {
                    mode,
                    only,
                    skip,
                    catalog_path: catalog,
                    json,
                },
            )
        }
        Commands::SelfUpdate { check, apply } => {
            modules::self_update::run(info, check || !apply, json).await
        }
    }
}

fn resolve_tweaks_mode(
    list: bool,
    list_backups: bool,
    apply: bool,
    revert: Option<PathBuf>,
    dock: Option<PathBuf>,
) -> TweaksMode {
    if list_backups {
        TweaksMode::ListBackups
    } else if let Some(backup) = revert {
        TweaksMode::Revert(backup)
    } else if let Some(layout) = dock {
        TweaksMode::Dock { layout, apply }
    } else if list {
        TweaksMode::List
    } else if apply {
        TweaksMode::Apply
    } else {
        TweaksMode::Diff
    }
}
