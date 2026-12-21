use std::sync::mpsc;

use anyhow::Result;
use kayra_tui::{TabKind, TabLoadResult, TuiAction, TuiHost};
use otuken_alaz::CleanProfile;
use otuken_core::model::PlatformInfo;
use otuken_core::update::UpdateSection;
use tokio::runtime::Handle;

use crate::modules::{
    self,
    clean::CleanOptions,
    setup::SetupOptions,
    tweaks::{TweaksMode, TweaksOptions},
    update::UpdateOptions,
};

pub struct KayraTuiHost {
    platform: PlatformInfo,
    runtime: Handle,
}

impl KayraTuiHost {
    pub const fn new(platform: PlatformInfo, runtime: Handle) -> Self {
        Self { platform, runtime }
    }
}

impl TuiHost for KayraTuiHost {
    fn load_tab(&self, tab: TabKind, tx: mpsc::Sender<TabLoadResult>) {
        let platform = self.platform.clone();
        self.runtime.spawn(async move {
            let report = match tab {
                TabKind::Setup => {
                    modules::setup::list_report(&platform, None).map_err(|e| e.to_string())
                }
                TabKind::Update => {
                    Ok(modules::update::check_report(&platform, &UpdateSection::ALL).await)
                }
                TabKind::Clean => tokio::task::spawn_blocking(move || {
                    modules::clean::scan_report(&platform, CleanProfile::Safe, None)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string())),
                TabKind::Doctor => tokio::task::spawn_blocking(move || {
                    Ok(modules::doctor::build_report(&platform, false))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string())),
                TabKind::Backup => tokio::task::spawn_blocking(move || {
                    Ok(modules::backup::build_report(&platform, None, false, true))
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string())),
                TabKind::Tweaks => tokio::task::spawn_blocking(move || {
                    modules::tweaks::build_report(&platform, None, None, None)
                        .map_err(|e| e.to_string())
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string())),
            };
            let _ = tx.send(TabLoadResult { tab, report });
        });
    }

    fn execute_interactive(&self, action: &TuiAction) -> Result<()> {
        let platform = self.platform.clone();
        match action {
            TuiAction::ApplySetup { preset_id } => self.runtime.block_on(modules::setup::run(
                &platform,
                SetupOptions {
                    preset_id: Some(preset_id.clone()),
                    apps: Vec::new(),
                    file: None,
                    export: None,
                    catalog_path: None,
                    dry_run: false,
                    yes: false,
                    json: false,
                },
            )),
            TuiAction::ApplyUpdate { sections } => {
                let only = if sections.is_empty() {
                    None
                } else {
                    Some(sections.join(","))
                };
                self.runtime.block_on(modules::update::run(
                    &platform,
                    UpdateOptions {
                        dry_run: false,
                        only,
                        skip: None,
                        yes: false,
                        history: None,
                        json: false,
                    },
                ))
            }
            TuiAction::ApplyCleanSafe { rule_ids } => modules::clean::run(&CleanOptions {
                profile: CleanProfile::Safe,
                rules_path: None,
                only: if rule_ids.is_empty() {
                    None
                } else {
                    Some(rule_ids.join(","))
                },
                skip: None,
                backup_to: None,
                rust_targets: None,
                min_age_days: 14,
                containers: false,
                dry_run: false,
                json: false,
            }),
            TuiAction::RunDoctor { fix } => modules::doctor::run(&platform, *fix, false),
            TuiAction::RunBackupDryRun => {
                modules::backup::run(&platform, None, None, false, true, false)
            }
            TuiAction::ApplyTweaks { only } => modules::tweaks::run(
                &platform,
                &TweaksOptions {
                    mode: TweaksMode::Apply,
                    only: only.clone(),
                    skip: None,
                    catalog_path: None,
                    json: false,
                },
            ),
        }
    }
}
