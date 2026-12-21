use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use otuken_alaz::CleanProfile;
use otuken_core::fs_utils::format_bytes;
use otuken_core::history::HistoryEntry;
use otuken_core::model::{
    AppEntry, AppPresetBundle, CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo, RiskLevel,
};
use otuken_core::self_update::ReleaseCheck;

/// Navigation sections in the Kayra desktop sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GuiModule {
    Overview = 0,
    Setup = 1,
    Update = 2,
    Clean = 3,
    Doctor = 4,
    Backup = 5,
    Tweaks = 6,
}

impl GuiModule {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Setup,
        Self::Update,
        Self::Clean,
        Self::Doctor,
        Self::Backup,
        Self::Tweaks,
    ];

    pub const DATA_MODULES: [Self; 6] = [
        Self::Setup,
        Self::Update,
        Self::Clean,
        Self::Doctor,
        Self::Backup,
        Self::Tweaks,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Setup => "Setup",
            Self::Update => "Update",
            Self::Clean => "Clean (Alaz)",
            Self::Doctor => "Doctor",
            Self::Backup => "Backup",
            Self::Tweaks => "Tweaks",
        }
    }

    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Overview => "System health snapshot, disk reclaimables, and recent activity",
            Self::Setup => {
                "Ninite/WinUtil-style macOS app & mise runtime catalog with one-click presets"
            }
            Self::Update => {
                "Parallel updater across Homebrew, mise, npm, pnpm, CocoaPods, VS Code & Skills"
            }
            Self::Clean => "Hard-whitelisted Alaz cache scanner & profile-based cleaner",
            Self::Doctor => {
                "Environment diagnostics (CLI tools, macOS shims, Java, Starship, containers)"
            }
            Self::Backup => "SHA-256 verified dotfiles & toolchain inventory snapshots",
            Self::Tweaks => "Backup-first, reversible macOS tweaks with lossless revert",
        }
    }

    #[must_use]
    pub const fn supports_multi_select(self) -> bool {
        matches!(
            self,
            Self::Setup | Self::Update | Self::Clean | Self::Tweaks
        )
    }

    #[must_use]
    pub const fn primary_action_label(self) -> &'static str {
        match self {
            Self::Overview => "Refresh All",
            Self::Setup => "Install Selected",
            Self::Update => "Update Selected",
            Self::Clean => "Clean Selected",
            Self::Doctor => "Run Auto-Fix",
            Self::Backup => "Create Snapshot",
            Self::Tweaks => "Apply Selected",
        }
    }
}

/// Filter applied to the active module's diagnostic list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    All,
    Actionable,
    Ok,
    Skipped,
}

impl StatusFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Actionable, Self::Ok, Self::Skipped];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Actionable => "Actionable",
            Self::Ok => "OK",
            Self::Skipped => "Skipped",
        }
    }

    #[must_use]
    pub const fn matches(self, status: CheckStatus) -> bool {
        match self {
            Self::All => true,
            Self::Actionable => matches!(status, CheckStatus::Warn | CheckStatus::Error),
            Self::Ok => matches!(status, CheckStatus::Ok),
            Self::Skipped => matches!(status, CheckStatus::Skipped),
        }
    }
}

/// Enriched metadata for the Ninite/WinUtil-style Setup catalog view.
#[derive(Debug, Clone, Default)]
pub struct SetupMeta {
    pub categories: Vec<String>,
    pub selected_category: Option<String>,
    pub active_preset_id: Option<String>,
    pub foss_only: bool,
    pub presets: Vec<AppPresetBundle>,
    pub apps: BTreeMap<String, AppEntry>,
}

impl SetupMeta {
    #[must_use]
    pub fn category_title(slug: &str) -> &'static str {
        match slug {
            "editors-terminals" => "Editors & Terminals",
            "runtimes" => "Dev Runtimes (mise)",
            "utilities" => "Utilities & CLI",
            "containers-cloud" => "Containers & Cloud",
            "browsers" => "Browsers",
            "communication-media" => "Communication & Media",
            _ => "Other",
        }
    }
}

/// Enriched metadata for the Clean (Alaz) view.
#[derive(Debug, Clone)]
pub struct CleanMeta {
    pub profile: CleanProfile,
    pub total_reclaimable_bytes: u64,
    pub rule_bytes: BTreeMap<String, u64>,
    pub rule_risks: BTreeMap<String, RiskLevel>,
}

impl Default for CleanMeta {
    fn default() -> Self {
        Self {
            profile: CleanProfile::Safe,
            total_reclaimable_bytes: 0,
            rule_bytes: BTreeMap::new(),
            rule_risks: BTreeMap::new(),
        }
    }
}

/// Enriched metadata for the Backup view.
#[derive(Debug, Clone, Default)]
pub struct BackupMeta {
    pub backup_root: PathBuf,
    pub snapshots: Vec<PathBuf>,
}

impl BackupMeta {
    #[must_use]
    pub fn latest_snapshot(&self) -> Option<&PathBuf> {
        self.snapshots.first()
    }
}

/// Enriched metadata for the Tweaks view.
#[derive(Debug, Clone, Default)]
pub struct TweaksMeta {
    pub categories: Vec<String>,
    pub selected_category: Option<String>,
    pub latest_backup_path: Option<PathBuf>,
    pub rule_categories: BTreeMap<String, String>,
    pub has_fda_blocked: bool,
}

/// Concrete backend operation represented by a confirmation modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionKind {
    InstallApps(Vec<String>),
    ApplyUpdates(Vec<String>),
    CleanRules {
        profile: CleanProfile,
        targets: Vec<String>,
    },
    DoctorAutoFix,
    CreateBackupSnapshot,
    VerifyLatestBackup(PathBuf),
    ApplyTweaks(Vec<String>),
    RevertLatestTweaks(PathBuf),
    SelfUpdate(ReleaseCheck),
}

/// Interactive confirmation request displayed before any mutating operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingAction {
    pub kind: ActionKind,
    pub module: GuiModule,
    pub title: String,
    pub description: String,
    pub targets: Vec<String>,
}

/// Per-module view state inside the desktop workspace.
#[derive(Debug, Clone)]
pub struct ModuleViewState {
    pub loading: bool,
    pub error: Option<String>,
    pub items: Vec<DiagnosticItem>,
    pub selected_index: Option<usize>,
    pub checked_ids: BTreeSet<String>,
    pub status_filter: StatusFilter,
}

impl Default for ModuleViewState {
    fn default() -> Self {
        Self {
            loading: true,
            error: None,
            items: Vec::new(),
            selected_index: None,
            checked_ids: BTreeSet::new(),
            status_filter: StatusFilter::All,
        }
    }
}

impl ModuleViewState {
    pub fn apply_result(&mut self, result: std::result::Result<ModuleReport, String>) {
        self.loading = false;
        match result {
            Ok(report) => {
                self.error = None;
                self.items = report.items;
                if self.items.is_empty() {
                    self.selected_index = None;
                } else {
                    self.selected_index = Some(
                        self.selected_index
                            .map_or(0, |idx| idx.min(self.items.len() - 1)),
                    );
                }
                let valid: BTreeSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
                self.checked_ids.retain(|id| valid.contains(id.as_str()));
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    pub fn select(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.selected_index = Some(idx);
        }
    }

    pub fn toggle_checked(&mut self, id: &str) {
        if !self.checked_ids.remove(id) {
            self.checked_ids.insert(id.to_string());
        }
    }

    pub fn select_all_actionable(&mut self) {
        for item in &self.items {
            if item.status == CheckStatus::Warn && item.id != "clean-total" {
                self.checked_ids.insert(item.id.clone());
            }
        }
    }

    pub fn clear_checked(&mut self) {
        self.checked_ids.clear();
    }

    #[must_use]
    pub fn selected_item(&self) -> Option<&DiagnosticItem> {
        self.selected_index.and_then(|idx| self.items.get(idx))
    }

    #[must_use]
    pub fn status_counts(&self) -> (usize, usize, usize, usize) {
        let mut ok = 0;
        let mut warn = 0;
        let mut skipped = 0;
        let mut error = 0;
        for item in &self.items {
            if item.id == "clean-total" {
                continue;
            }
            match item.status {
                CheckStatus::Ok => ok += 1,
                CheckStatus::Warn => warn += 1,
                CheckStatus::Skipped => skipped += 1,
                CheckStatus::Error => error += 1,
            }
        }
        (ok, warn, skipped, error)
    }

    #[must_use]
    pub fn actionable_targets(&self) -> Vec<String> {
        if !self.checked_ids.is_empty() {
            return self
                .checked_ids
                .iter()
                .filter(|id| id.as_str() != "clean-total")
                .cloned()
                .collect();
        }
        if let Some(item) = self.selected_item()
            && item.status == CheckStatus::Warn
            && item.id != "clean-total"
        {
            return vec![item.id.clone()];
        }
        self.items
            .iter()
            .filter(|i| i.status == CheckStatus::Warn && i.id != "clean-total")
            .map(|i| i.id.clone())
            .collect()
    }
}

/// Complete UI-agnostic state model for `kayra-gui`.
#[derive(Debug)]
pub struct GuiState {
    pub platform: PlatformInfo,
    pub active_module: GuiModule,
    pub modules: [ModuleViewState; 7],
    pub setup_meta: SetupMeta,
    pub clean_meta: CleanMeta,
    pub backup_meta: BackupMeta,
    pub tweaks_meta: TweaksMeta,
    pub history: Vec<HistoryEntry>,
    pub release_check: Option<ReleaseCheck>,
    pub update_banner_dismissed: bool,
    pub pending_action: Option<PendingAction>,
    pub action_running: bool,
    pub log_open: bool,
    pub log_lines: Vec<String>,
}

impl GuiState {
    #[must_use]
    pub fn new(platform: PlatformInfo) -> Self {
        let mut modules: [ModuleViewState; 7] = std::array::from_fn(|_| ModuleViewState::default());
        modules[GuiModule::Overview.index()].loading = false;
        Self {
            platform,
            active_module: GuiModule::Overview,
            modules,
            setup_meta: SetupMeta::default(),
            clean_meta: CleanMeta::default(),
            backup_meta: BackupMeta::default(),
            tweaks_meta: TweaksMeta::default(),
            history: Vec::new(),
            release_check: None,
            update_banner_dismissed: false,
            pending_action: None,
            action_running: false,
            log_open: false,
            log_lines: Vec::new(),
        }
    }

    /// Check all not-yet-installed apps belonging to a quick-select preset bundle.
    pub fn select_setup_preset(&mut self, preset_id: &str) -> usize {
        let Some(bundle) = self
            .setup_meta
            .presets
            .iter()
            .find(|p| p.id == preset_id)
            .cloned()
        else {
            return 0;
        };
        self.setup_meta.active_preset_id = Some(preset_id.to_string());
        let setup_mod = &mut self.modules[GuiModule::Setup.index()];
        setup_mod.checked_ids.clear();
        let mut added = 0;
        for app_id in &bundle.apps {
            let is_missing = setup_mod
                .items
                .iter()
                .any(|item| item.id == *app_id && item.status == CheckStatus::Warn);
            if is_missing {
                setup_mod.checked_ids.insert(app_id.clone());
                added += 1;
            }
        }
        added
    }

    /// Toggle all not-yet-installed apps inside a single Setup category.
    pub fn toggle_setup_category(&mut self, category: &str) {
        self.setup_meta.active_preset_id = None;
        let matching_missing: Vec<String> = self.modules[GuiModule::Setup.index()]
            .items
            .iter()
            .filter(|item| {
                item.status == CheckStatus::Warn
                    && self
                        .setup_meta
                        .apps
                        .get(&item.id)
                        .is_some_and(|app| app.category == category)
            })
            .map(|item| item.id.clone())
            .collect();

        if matching_missing.is_empty() {
            return;
        }
        let setup_mod = &mut self.modules[GuiModule::Setup.index()];
        let all_checked = matching_missing
            .iter()
            .all(|id| setup_mod.checked_ids.contains(id));
        if all_checked {
            for id in &matching_missing {
                setup_mod.checked_ids.remove(id);
            }
        } else {
            for id in matching_missing {
                setup_mod.checked_ids.insert(id);
            }
        }
    }

    /// Returns true if at least one missing app exists in `category` and all of them are checked.
    #[must_use]
    pub fn is_setup_category_selected(&self, category: &str) -> bool {
        let setup_mod = self.module(GuiModule::Setup);
        let mut count = 0;
        for item in &setup_mod.items {
            if item.status == CheckStatus::Warn
                && self
                    .setup_meta
                    .apps
                    .get(&item.id)
                    .is_some_and(|app| app.category == category)
            {
                count += 1;
                if !setup_mod.checked_ids.contains(&item.id) {
                    return false;
                }
            }
        }
        count > 0
    }

    /// Build a new user custom preset bundle from the currently checked (or installed) apps.
    #[must_use]
    pub fn build_new_custom_preset(&self) -> Option<AppPresetBundle> {
        let setup_mod = self.module(GuiModule::Setup);
        let apps: Vec<String> = if setup_mod.checked_ids.is_empty() {
            setup_mod
                .items
                .iter()
                .filter(|i| i.status == CheckStatus::Ok)
                .map(|i| i.id.clone())
                .collect()
        } else {
            setup_mod.checked_ids.iter().cloned().collect()
        };
        if apps.is_empty() {
            return None;
        }
        let mut idx = 1_usize;
        while self
            .setup_meta
            .presets
            .iter()
            .any(|p| p.id == format!("custom-{idx}"))
        {
            idx += 1;
        }
        Some(AppPresetBundle {
            id: format!("custom-{idx}"),
            name: format!("Custom {idx}"),
            description: format!("User-saved custom preset ({} apps)", apps.len()),
            apps,
        })
    }

    #[must_use]
    pub fn module(&self, module: GuiModule) -> &ModuleViewState {
        &self.modules[module.index()]
    }

    #[must_use]
    pub fn active(&self) -> &ModuleViewState {
        &self.modules[self.active_module.index()]
    }

    pub fn active_mut(&mut self) -> &mut ModuleViewState {
        &mut self.modules[self.active_module.index()]
    }

    pub fn set_module(&mut self, module: GuiModule) {
        self.active_module = module;
    }

    pub fn push_log(&mut self, line: impl Into<String>) {
        self.log_lines.push(line.into());
        if self.log_lines.len() > 300 {
            let excess = self.log_lines.len() - 300;
            self.log_lines.drain(0..excess);
        }
    }

    /// Return filtered `(original_index, &DiagnosticItem)` rows for the active module.
    #[must_use]
    pub fn filtered_items(&self, module: GuiModule) -> Vec<(usize, &DiagnosticItem)> {
        let state = self.module(module);
        state
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if item.id == "clean-total" {
                    return false;
                }
                if !state.status_filter.matches(item.status) {
                    return false;
                }
                if module == GuiModule::Setup {
                    if let Some(cat) = &self.setup_meta.selected_category
                        && self
                            .setup_meta
                            .apps
                            .get(&item.id)
                            .is_none_or(|app| &app.category != cat)
                    {
                        return false;
                    }
                    if self.setup_meta.foss_only
                        && self
                            .setup_meta
                            .apps
                            .get(&item.id)
                            .is_none_or(|app| !app.foss)
                    {
                        return false;
                    }
                }
                if module == GuiModule::Tweaks
                    && let Some(cat) = &self.tweaks_meta.selected_category
                {
                    return self
                        .tweaks_meta
                        .rule_categories
                        .get(&item.id)
                        .is_some_and(|rule_cat| rule_cat == cat);
                }
                true
            })
            .collect()
    }

    /// Total reclaimable bytes for currently checked Clean rules (or all actionable if none checked).
    #[must_use]
    pub fn selected_clean_bytes(&self) -> u64 {
        let state = self.module(GuiModule::Clean);
        if state.checked_ids.is_empty() {
            return self.clean_meta.total_reclaimable_bytes;
        }
        state
            .checked_ids
            .iter()
            .filter_map(|id| self.clean_meta.rule_bytes.get(id))
            .copied()
            .sum()
    }

    /// Build a confirmation modal payload for a single-item quick action.
    #[must_use]
    pub fn build_single_item_action(
        &self,
        module: GuiModule,
        item: &DiagnosticItem,
    ) -> Option<PendingAction> {
        if self.action_running {
            return None;
        }
        match module {
            GuiModule::Setup => Some(PendingAction {
                kind: ActionKind::InstallApps(vec![item.id.clone()]),
                module,
                title: format!("Install {}", item.label),
                description: format!(
                    "Install '{}' via Homebrew / mise. Already-installed packages are skipped.",
                    item.label
                ),
                targets: vec![item.id.clone()],
            }),
            GuiModule::Update => Some(PendingAction {
                kind: ActionKind::ApplyUpdates(vec![item.id.clone()]),
                module,
                title: format!("Update {}", item.label),
                description: format!("Run non-interactive update for '{}'.", item.id),
                targets: vec![item.id.clone()],
            }),
            GuiModule::Clean => {
                let bytes = self
                    .clean_meta
                    .rule_bytes
                    .get(&item.id)
                    .copied()
                    .unwrap_or(0);
                Some(PendingAction {
                    kind: ActionKind::CleanRules {
                        profile: self.clean_meta.profile,
                        targets: vec![item.id.clone()],
                    },
                    module,
                    title: format!("Clean '{}' ({})", item.label, format_bytes(bytes)),
                    description: format!(
                        "Purge '{}' under {:?} profile. Whitelisted paths are strictly protected.",
                        item.id, self.clean_meta.profile
                    ),
                    targets: vec![item.id.clone()],
                })
            }
            GuiModule::Tweaks => Some(PendingAction {
                kind: ActionKind::ApplyTweaks(vec![item.id.clone()]),
                module,
                title: format!("Apply Tweak '{}'", item.id),
                description: format!(
                    "Write '{}' after creating a lossless JSON backup.",
                    item.label
                ),
                targets: vec![item.id.clone()],
            }),
            _ => None,
        }
    }

    /// Build a confirmation modal payload for the active module's primary action.
    #[must_use]
    pub fn build_pending_action(&self, module: GuiModule) -> Option<PendingAction> {
        let state = self.module(module);
        if state.loading || self.action_running {
            return None;
        }

        match module {
            GuiModule::Overview => None,
            GuiModule::Setup => {
                let targets = state.actionable_targets();
                if targets.is_empty() {
                    return None;
                }
                Some(PendingAction {
                    kind: ActionKind::InstallApps(targets.clone()),
                    module,
                    title: format!("Install {} Selected App(s)", targets.len()),
                    description:
                        "Install missing Homebrew casks, formulae, and mise runtimes with live streaming output."
                            .into(),
                    targets,
                })
            }
            GuiModule::Update => {
                let targets = state.actionable_targets();
                if targets.is_empty() {
                    return None;
                }
                Some(PendingAction {
                    kind: ActionKind::ApplyUpdates(targets.clone()),
                    module,
                    title: format!("Update {} Source(s)", targets.len()),
                    description: "Run non-interactive updates for the selected outdated package managers and stream live output."
                        .into(),
                    targets,
                })
            }
            GuiModule::Clean => {
                let targets = state.actionable_targets();
                if targets.is_empty() {
                    return None;
                }
                let bytes: u64 = targets
                    .iter()
                    .filter_map(|id| self.clean_meta.rule_bytes.get(id))
                    .copied()
                    .sum();
                Some(PendingAction {
                    kind: ActionKind::CleanRules {
                        profile: self.clean_meta.profile,
                        targets: targets.clone(),
                    },
                    module,
                    title: format!(
                        "Clean {} Rule(s) — {} ({:?})",
                        targets.len(),
                        format_bytes(bytes),
                        self.clean_meta.profile
                    ),
                    description: "Purge selected caches with Alaz. Hard-whitelisted personal/project paths are strictly protected."
                        .into(),
                    targets,
                })
            }
            GuiModule::Doctor => Some(PendingAction {
                kind: ActionKind::DoctorAutoFix,
                module,
                title: "Run Doctor Auto-Fix".into(),
                description:
                    "Repair safe, non-sudo issues (missing GUI CLI shims and Starship shell cache)."
                        .into(),
                targets: vec!["doctor --fix".into()],
            }),
            GuiModule::Backup => Some(PendingAction {
                kind: ActionKind::CreateBackupSnapshot,
                module,
                title: "Create SHA-256 Verified Backup Snapshot".into(),
                description: format!(
                    "Snapshot dotfiles and toolchain inventories into {} with symlinks.json and SHA256SUMS.",
                    self.backup_meta.backup_root.display()
                ),
                targets: vec![self.backup_meta.backup_root.display().to_string()],
            }),
            GuiModule::Tweaks => {
                let targets = state.actionable_targets();
                if targets.is_empty() {
                    return None;
                }
                Some(PendingAction {
                    kind: ActionKind::ApplyTweaks(targets.clone()),
                    module,
                    title: format!("Apply {} OS Tweak(s)", targets.len()),
                    description: "A lossless JSON backup is automatically written before any preference is changed."
                        .into(),
                    targets,
                })
            }
        }
    }

    /// Build a confirmation modal for reverting the latest saved tweak backup.
    #[must_use]
    pub fn build_revert_tweaks_action(&self) -> Option<PendingAction> {
        if self.action_running {
            return None;
        }
        let path = self.tweaks_meta.latest_backup_path.clone()?;
        Some(PendingAction {
            kind: ActionKind::RevertLatestTweaks(path.clone()),
            module: GuiModule::Tweaks,
            title: "Revert Latest Tweak Backup".into(),
            description: format!(
                "Restore original OS preference values (and delete previously unset keys) from {}.",
                path.display()
            ),
            targets: vec![path.display().to_string()],
        })
    }

    /// Build a confirmation modal for verifying the latest backup snapshot.
    #[must_use]
    pub fn build_verify_backup_action(&self) -> Option<PendingAction> {
        if self.action_running {
            return None;
        }
        let path = self.backup_meta.latest_snapshot()?.clone();
        Some(PendingAction {
            kind: ActionKind::VerifyLatestBackup(path.clone()),
            module: GuiModule::Backup,
            title: "Verify Latest Backup Snapshot".into(),
            description: format!("Recompute and verify SHA256SUMS inside {}.", path.display()),
            targets: vec![path.display().to_string()],
        })
    }
}

#[cfg(test)]
mod tests {
    use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport};
    use otuken_core::platform;

    use super::*;

    fn sample_report(items: Vec<DiagnosticItem>) -> ModuleReport {
        ModuleReport {
            module: "test".into(),
            dry_run: true,
            platform: platform::detect(),
            items,
        }
    }

    #[test]
    fn module_selection_and_multi_select_action_building_work() {
        let mut state = GuiState::new(platform::detect());
        assert_eq!(state.active_module, GuiModule::Overview);
        state.set_module(GuiModule::Tweaks);

        let report = sample_report(vec![
            DiagnosticItem {
                id: "finder-show-hidden".into(),
                label: "[finder] Show hidden files".into(),
                status: CheckStatus::Warn,
                message: "unset -> true".into(),
                remediation: None,
            },
            DiagnosticItem {
                id: "dock-autohide".into(),
                label: "[dock] Autohide Dock".into(),
                status: CheckStatus::Warn,
                message: "false -> true".into(),
                remediation: None,
            },
        ]);
        state.active_mut().apply_result(Ok(report));
        state.active_mut().toggle_checked("dock-autohide");

        let action = state
            .build_pending_action(GuiModule::Tweaks)
            .expect("action");
        assert_eq!(action.targets, vec!["dock-autohide"]);
    }

    #[test]
    fn clean_action_excludes_summary_total_row_and_sums_selected_bytes() {
        let mut state = GuiState::new(platform::detect());
        state.set_module(GuiModule::Clean);
        state.clean_meta.total_reclaimable_bytes = 3_000;
        state
            .clean_meta
            .rule_bytes
            .insert("npm-cache".into(), 1_000);
        state
            .clean_meta
            .rule_bytes
            .insert("gradle-caches".into(), 2_000);

        let report = sample_report(vec![
            DiagnosticItem {
                id: "npm-cache".into(),
                label: "npm Cache".into(),
                status: CheckStatus::Warn,
                message: "Zero risk — 1.0 KiB".into(),
                remediation: None,
            },
            DiagnosticItem {
                id: "gradle-caches".into(),
                label: "Gradle Caches".into(),
                status: CheckStatus::Warn,
                message: "Zero risk — 2.0 KiB".into(),
                remediation: None,
            },
            DiagnosticItem {
                id: "clean-total".into(),
                label: "Total Reclaimable".into(),
                status: CheckStatus::Warn,
                message: "3.0 KiB".into(),
                remediation: None,
            },
        ]);
        state.active_mut().apply_result(Ok(report));
        assert_eq!(state.selected_clean_bytes(), 3_000);

        state.active_mut().toggle_checked("npm-cache");
        assert_eq!(state.selected_clean_bytes(), 1_000);

        let action = state
            .build_pending_action(GuiModule::Clean)
            .expect("action");
        assert_eq!(action.targets, vec!["npm-cache"]);
    }

    #[test]
    fn status_filter_and_tweaks_category_filter_work() {
        let mut state = GuiState::new(platform::detect());
        state.set_module(GuiModule::Tweaks);
        state
            .tweaks_meta
            .rule_categories
            .insert("finder-a".into(), "finder".into());
        state
            .tweaks_meta
            .rule_categories
            .insert("dock-b".into(), "dock".into());

        let report = sample_report(vec![
            DiagnosticItem {
                id: "finder-a".into(),
                label: "[finder] A".into(),
                status: CheckStatus::Ok,
                message: "already set".into(),
                remediation: None,
            },
            DiagnosticItem {
                id: "dock-b".into(),
                label: "[dock] B".into(),
                status: CheckStatus::Warn,
                message: "unset -> true".into(),
                remediation: None,
            },
        ]);
        state.active_mut().apply_result(Ok(report));
        assert_eq!(state.filtered_items(GuiModule::Tweaks).len(), 2);

        state.tweaks_meta.selected_category = Some("dock".into());
        assert_eq!(state.filtered_items(GuiModule::Tweaks).len(), 1);

        state.active_mut().status_filter = StatusFilter::Ok;
        assert_eq!(state.filtered_items(GuiModule::Tweaks).len(), 0);
    }
}
