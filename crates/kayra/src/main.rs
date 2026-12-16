mod modules;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use otuken_alaz::CleanProfile;
use otuken_core::fs_utils::ensure_valid_cwd;
use otuken_core::platform;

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
    /// Inspect or apply declarative developer environment presets.
    Setup {
        /// List available presets for the current platform.
        #[arg(long)]
        list: bool,
        /// Preset ID to inspect or apply (e.g. minimal, web, mobile, systems).
        #[arg(long)]
        preset: Option<String>,
        /// Optional custom presets YAML file.
        #[arg(long)]
        catalog: Option<PathBuf>,
        /// Preview actions without modifying the system (default).
        #[arg(long, default_value_t = true)]
        dry_run: bool,
    },
    /// Run parallel update checks across installed package & runtime managers.
    Update {
        /// Read-only check mode (default).
        #[arg(long)]
        check: bool,
        /// Apply available updates (Phase 1+).
        #[arg(long)]
        apply: bool,
    },
    /// Scan or clean developer caches using the Alaz whitelist-protected engine.
    Clean {
        /// Maximum risk profile to include.
        #[arg(long, value_enum, default_value_t = CleanProfileArg::Safe)]
        profile: CleanProfileArg,
        /// Optional custom clean-rules YAML file.
        #[arg(long)]
        rules: Option<PathBuf>,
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
    /// Preview or create a SHA-256 verified dotfiles & toolchain inventory snapshot.
    Backup {
        /// Destination directory for snapshot output.
        #[arg(long)]
        output: Option<PathBuf>,
        /// Include SSH keys (explicit opt-in; handle backups with encryption).
        #[arg(long)]
        include_ssh: bool,
        /// Write files instead of dry-run preview.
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
        None => kayra_tui::run(info),
        Some(Commands::Setup {
            list,
            preset,
            catalog,
            dry_run,
        }) => modules::setup::run(
            &info,
            list,
            preset.as_deref(),
            catalog.as_deref(),
            dry_run,
            cli.json,
        ),
        Some(Commands::Update { check, apply }) => {
            let dry_run = check || !apply;
            modules::update::run(&info, dry_run, cli.json).await
        }
        Some(Commands::Clean {
            profile,
            rules,
            apply,
        }) => modules::clean::run(profile.into(), rules.as_deref(), !apply, cli.json),
        Some(Commands::Doctor { fix }) => modules::doctor::run(&info, fix, cli.json),
        Some(Commands::Backup {
            output,
            include_ssh,
            apply,
        }) => modules::backup::run(&info, output.as_deref(), include_ssh, !apply, cli.json),
    }
}
