use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AsyncApp, Context, Div, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    WeakEntity, Window, div, px, rgb, rgba,
};
use otuken_alaz::CleanProfile;
use otuken_core::fs_utils::format_bytes;
use otuken_core::model::{CheckStatus, DiagnosticItem};
use otuken_core::platform;
use otuken_core::self_update::ReleaseCheck;

use crate::backend::{self, LoadedModuleData};
use crate::state::{ActionKind, GuiModule, GuiState, PendingAction, StatusFilter};
use crate::theme::{
    ACCENT_AMBER, ACCENT_CYAN, BG_CANVAS, BG_CARD, BG_ROW_HOVER, BG_ROW_SELECTED, BG_SIDEBAR,
    BG_SURFACE, BORDER_STRONG, BORDER_SUBTLE, BtnKind, STATUS_ERR, STATUS_OK, STATUS_SKIP,
    STATUS_WARN, TEXT_DIM, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY, compact_timestamp, kpi_pill,
    risk_color, risk_label, small_badge, status_color, status_glyph, status_label, status_tint,
    ui_button,
};
#[cfg(target_os = "macos")]
use crate::tray::{MacOsTray, TrayCommand};

pub struct KayraApp {
    state: GuiState,
    focus_handle: FocusHandle,
    #[cfg(target_os = "macos")]
    tray: Option<MacOsTray>,
}

impl KayraApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let info = platform::detect();
        let focus_handle = cx.focus_handle();
        #[cfg(target_os = "macos")]
        let tray = MacOsTray::new();

        let app = Self {
            state: GuiState::new(info),
            focus_handle,
            #[cfg(target_os = "macos")]
            tray,
        };
        app.spawn_refresh_all(cx);
        Self::spawn_check_self_update(cx);
        #[cfg(target_os = "macos")]
        if app.tray.is_some() {
            Self::spawn_tray_poller(cx);
        }
        app
    }

    fn spawn_check_self_update(cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let check = bg.spawn(async move { backend::check_self_update() }).await;
            if let Some(info) = check {
                let _ = this.update(cx, |app, cx| {
                    app.state.release_check = Some(info);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    #[cfg(target_os = "macos")]
    fn spawn_tray_poller(cx: &mut Context<Self>) {
        let timer_bg = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                timer_bg.timer(Duration::from_millis(150)).await;
                let keep_going = this.update(cx, |app, cx| {
                    let Some(tray) = &app.tray else {
                        return;
                    };
                    if let Some(cmd) = tray.poll_command() {
                        match cmd {
                            TrayCommand::OpenWindow => {
                                cx.activate(true);
                            }
                            TrayCommand::RefreshAll => {
                                cx.activate(true);
                                app.state.set_module(GuiModule::Overview);
                                app.refresh_active(cx);
                            }
                            TrayCommand::Quit => {
                                cx.quit();
                            }
                        }
                    }
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn sync_tray_status(&self) {
        #[cfg(target_os = "macos")]
        if let Some(tray) = &self.tray {
            let (_, pending_updates, _, _) = self.state.module(GuiModule::Update).status_counts();
            let reclaimable = self.state.clean_meta.total_reclaimable_bytes;
            tray.update_status(pending_updates, reclaimable);
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.state.pending_action.is_some() {
            self.state.pending_action = None;
            cx.notify();
            return;
        }
        if event.keystroke.modifiers.platform {
            match key {
                "1" => {
                    self.state.set_module(GuiModule::Overview);
                    cx.notify();
                }
                "2" => {
                    self.state.set_module(GuiModule::Setup);
                    cx.notify();
                }
                "3" => {
                    self.state.set_module(GuiModule::Update);
                    cx.notify();
                }
                "4" => {
                    self.state.set_module(GuiModule::Clean);
                    cx.notify();
                }
                "5" => {
                    self.state.set_module(GuiModule::Doctor);
                    cx.notify();
                }
                "6" => {
                    self.state.set_module(GuiModule::Backup);
                    cx.notify();
                }
                "7" => {
                    self.state.set_module(GuiModule::Tweaks);
                    cx.notify();
                }
                "r" if !self.state.action_running => {
                    self.refresh_active(cx);
                }
                _ => {}
            }
        }
    }

    fn render_update_banner(&self, check: &ReleaseCheck, cx: &mut Context<Self>) -> Div {
        let check_clone = check.clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_6()
            .py_2()
            .bg(rgba(0xf59e_0b1f))
            .border_b_1()
            .border_color(rgb(ACCENT_AMBER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(ACCENT_AMBER))
                            .child("✦"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(format!(
                                "Kayra v{} is available (current: v{})",
                                check.latest_version, check.current_version
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        ui_button(
                            "banner-self-update-btn",
                            "Update Now",
                            BtnKind::Primary,
                            true,
                            self.state.action_running,
                        )
                        .when(!self.state.action_running, |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| {
                                this.state.pending_action = Some(PendingAction {
                                    kind: ActionKind::SelfUpdate(check_clone.clone()),
                                    module: GuiModule::Overview,
                                    title: format!(
                                        "Update Kayra to v{}",
                                        check_clone.latest_version
                                    ),
                                    description: format!(
                                        "Upgrade Kayra from v{} to v{} ({}).",
                                        check_clone.current_version,
                                        check_clone.latest_version,
                                        check_clone.install_method.as_str()
                                    ),
                                    targets: vec![check_clone.release_url.clone()],
                                });
                                cx.notify();
                            }))
                        }),
                    )
                    .child(
                        ui_button("banner-dismiss-btn", "×", BtnKind::Ghost, true, false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.state.update_banner_dismissed = true;
                                cx.notify();
                            }),
                        ),
                    ),
            )
    }

    const fn module_icon(module: GuiModule) -> &'static str {
        match module {
            GuiModule::Overview => "◈",
            GuiModule::Setup => "⚙",
            GuiModule::Update => "↻",
            GuiModule::Clean => "✦",
            GuiModule::Doctor => "♥",
            GuiModule::Backup => "⛁",
            GuiModule::Tweaks => "❖",
        }
    }

    fn spawn_refresh_all(&self, cx: &mut Context<Self>) {
        Self::spawn_load_history(cx);
        for module in GuiModule::DATA_MODULES {
            self.spawn_load(module, cx);
        }
    }

    fn spawn_load_history(cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let entries = bg.spawn(async move { backend::load_history() }).await;
            let _ = this.update(cx, |app, cx| {
                app.state.history = entries;
                cx.notify();
            });
        })
        .detach();
    }

    fn spawn_load(&self, module: GuiModule, cx: &mut Context<Self>) {
        if module == GuiModule::Overview {
            self.spawn_refresh_all(cx);
            return;
        }
        let platform = self.state.platform.clone();
        let profile = self.state.clean_meta.profile;
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let result = bg
                .spawn(async move {
                    backend::load_module_data(&platform, module, profile).map_err(|e| e.to_string())
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(LoadedModuleData::Setup { report, mut meta }) => {
                        let first_load = app.state.setup_meta.apps.is_empty();
                        meta.selected_category = app
                            .state
                            .setup_meta
                            .selected_category
                            .clone()
                            .filter(|c| meta.categories.contains(c));
                        meta.active_preset_id
                            .clone_from(&app.state.setup_meta.active_preset_id);
                        meta.foss_only = app.state.setup_meta.foss_only;
                        app.state.setup_meta = meta;
                        app.state.modules[module.index()].apply_result(Ok(report));
                        if first_load {
                            let _ = app.state.select_setup_preset("authors-pick");
                        }
                    }
                    Ok(LoadedModuleData::Clean { report, meta }) => {
                        app.state.clean_meta = meta;
                        app.state.modules[module.index()].apply_result(Ok(report));
                    }
                    Ok(LoadedModuleData::Backup { report, meta }) => {
                        app.state.backup_meta = meta;
                        app.state.modules[module.index()].apply_result(Ok(report));
                    }
                    Ok(LoadedModuleData::Tweaks { report, mut meta }) => {
                        meta.selected_category = app
                            .state
                            .tweaks_meta
                            .selected_category
                            .clone()
                            .filter(|c| meta.categories.contains(c));
                        app.state.tweaks_meta = meta;
                        app.state.modules[module.index()].apply_result(Ok(report));
                    }
                    Ok(LoadedModuleData::Standard(report)) => {
                        app.state.modules[module.index()].apply_result(Ok(report));
                    }
                    Err(err) => {
                        app.state.modules[module.index()].apply_result(Err(err));
                    }
                }
                if matches!(module, GuiModule::Update | GuiModule::Clean) {
                    app.sync_tray_status();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_active(&mut self, cx: &mut Context<Self>) {
        let module = self.state.active_module;
        if module == GuiModule::Overview {
            for m in GuiModule::DATA_MODULES {
                self.state.modules[m.index()].loading = true;
            }
            cx.notify();
            self.spawn_refresh_all(cx);
        } else {
            self.state.modules[module.index()].loading = true;
            cx.notify();
            self.spawn_load(module, cx);
        }
    }

    fn set_clean_profile(&mut self, profile: CleanProfile, cx: &mut Context<Self>) {
        if self.state.clean_meta.profile == profile {
            return;
        }
        self.state.clean_meta.profile = profile;
        self.state.modules[GuiModule::Clean.index()].loading = true;
        self.state.modules[GuiModule::Clean.index()].clear_checked();
        cx.notify();
        self.spawn_load(GuiModule::Clean, cx);
    }

    fn confirm_and_run_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.state.pending_action.take() else {
            return;
        };
        self.state.action_running = true;
        self.state.log_open = true;
        self.state.push_log(format!("==> {}", action.title));
        cx.notify();

        let platform = self.state.platform.clone();
        let module = action.module;
        let bg = cx.background_executor().clone();
        let (tx, rx) = mpsc::channel::<String>();

        let worker = bg.spawn(async move {
            backend::execute_action_streaming(&platform, &action, |line| {
                let _ = tx.send(line);
            })
            .map_err(|e| e.to_string())
        });

        let timer_bg = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut worker_done = false;
            let mut final_res: Option<Result<(), String>> = None;

            let (done_tx, done_rx) = mpsc::channel::<Result<(), String>>();
            timer_bg
                .spawn(async move {
                    let res = worker.await;
                    let _ = done_tx.send(res);
                })
                .detach();

            while !worker_done {
                let mut batch = Vec::new();
                while let Ok(line) = rx.try_recv() {
                    batch.push(line);
                }
                if let Ok(res) = done_rx.try_recv() {
                    while let Ok(line) = rx.try_recv() {
                        batch.push(line);
                    }
                    final_res = Some(res);
                    worker_done = true;
                }
                if !batch.is_empty() {
                    let _ = this.update(cx, |app, cx| {
                        for line in batch {
                            app.state.push_log(line);
                        }
                        cx.notify();
                    });
                }
                if !worker_done {
                    timer_bg.timer(Duration::from_millis(80)).await;
                }
            }

            let _ = this.update(cx, |app, cx| {
                app.state.action_running = false;
                match final_res {
                    Some(Ok(())) => app.state.push_log("✓ Completed successfully."),
                    Some(Err(err)) => app.state.push_log(format!("✗ Error: {err}")),
                    None => app.state.push_log("✗ Action ended unexpectedly."),
                }
                app.state.modules[module.index()].loading = true;
                cx.notify();
                app.spawn_load(module, cx);
                Self::spawn_load_history(cx);
            });
        })
        .detach();
    }

    #[allow(clippy::too_many_lines)]
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.state.active_module;
        let host_badge = format!(
            "{} · {} · v{}",
            self.state.platform.os.as_str(),
            self.state.platform.arch,
            env!("CARGO_PKG_VERSION")
        );

        let mut nav_list = div().flex().flex_col().gap_1().flex_1();
        for module in GuiModule::ALL {
            let is_active = module == active;
            let mod_state = self.state.module(module);
            let badge = self.sidebar_badge(module, mod_state.loading);

            let row = div()
                .id(SharedString::from(format!("nav-{}", module.index())))
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .py(px(8.))
                .rounded_md()
                .cursor_pointer()
                .bg(if is_active {
                    rgb(BG_ROW_SELECTED)
                } else {
                    rgb(BG_SIDEBAR)
                })
                .hover(|s| s.bg(rgb(BG_ROW_HOVER)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.set_module(module);
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(3.)).h(px(14.)).rounded_full().bg(if is_active {
                            rgb(ACCENT_AMBER)
                        } else {
                            rgba(0x0000_0000)
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if is_active {
                                    rgb(ACCENT_AMBER)
                                } else {
                                    rgb(TEXT_DIM)
                                })
                                .child(Self::module_icon(module)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if is_active {
                                    rgb(TEXT_PRIMARY)
                                } else {
                                    rgb(TEXT_MUTED)
                                })
                                .child(module.title()),
                        ),
                )
                .child(badge);

            nav_list = nav_list.child(row);
        }

        let log_label = if self.state.log_open {
            format!("Hide Log ({})", self.state.log_lines.len())
        } else {
            format!("Activity Log ({})", self.state.log_lines.len())
        };

        div()
            .flex()
            .flex_col()
            .w(px(236.))
            .flex_shrink_0()
            .h_full()
            .bg(rgba(0x1014_1dd8))
            .border_r_1()
            .border_color(rgb(BORDER_SUBTLE))
            .pt(px(40.))
            .px_4()
            .pb_4()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pb_3()
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(10.)).rounded_full().bg(rgb(ACCENT_AMBER)))
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child("Kayra"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_DIM))
                            .child("Otuken Developer Toolbox"),
                    ),
            )
            .child(nav_list)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        ui_button("toggle-log-btn", log_label, BtnKind::Secondary, true, false)
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.log_open = !this.state.log_open;
                                cx.notify();
                            })),
                    )
                    .child(div().text_xs().text_color(rgb(TEXT_DIM)).child(host_badge))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().size(px(6.)).rounded_full().bg(rgb(STATUS_OK)))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_DIM))
                                    .child("Menu bar active · ⌘1–7 · ⌘R"),
                            ),
                    ),
            )
    }

    fn sidebar_badge(&self, module: GuiModule, loading: bool) -> Div {
        if module == GuiModule::Overview {
            return small_badge("Home", ACCENT_CYAN);
        }
        if loading {
            return small_badge("...", TEXT_DIM);
        }
        if module == GuiModule::Clean && self.state.clean_meta.total_reclaimable_bytes > 0 {
            return small_badge(
                format_bytes(self.state.clean_meta.total_reclaimable_bytes),
                STATUS_WARN,
            );
        }
        let (ok, warn, _, err) = self.state.module(module).status_counts();
        if err > 0 {
            small_badge(format!("{err}"), STATUS_ERR)
        } else if warn > 0 {
            small_badge(format!("{warn}"), STATUS_WARN)
        } else {
            small_badge(format!("{ok}"), STATUS_OK)
        }
    }

    #[allow(clippy::too_many_lines)]
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let module = self.state.active_module;
        let mod_state = self.state.active();
        let (ok, warn, skipped, err) = mod_state.status_counts();
        let can_run = if module == GuiModule::Overview {
            !self.state.action_running
        } else {
            self.state.build_pending_action(module).is_some()
        };
        let refresh_disabled = mod_state.loading || self.state.action_running;

        let mut header_bottom = div().flex().items_center().justify_between();
        if module == GuiModule::Overview {
            header_bottom = header_bottom.child(div().text_xs().text_color(rgb(TEXT_DIM)).child(
                "Live telemetry across all 6 Kayra modules — click any card to inspect or act.",
            ));
        } else {
            header_bottom = header_bottom
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(kpi_pill("OK", ok, STATUS_OK))
                        .child(kpi_pill("Actionable", warn, STATUS_WARN))
                        .child(kpi_pill("Skipped", skipped, STATUS_SKIP))
                        .child(kpi_pill("Errors", err, STATUS_ERR)),
                )
                .child(div().text_xs().text_color(rgb(ACCENT_AMBER)).child(
                    if mod_state.checked_ids.is_empty() {
                        String::new()
                    } else {
                        format!("{} selected", mod_state.checked_ids.len())
                    },
                ));
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(28.))
            .px_6()
            .pb_4()
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(module.title()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child(module.subtitle()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                ui_button(
                                    "refresh-btn",
                                    if mod_state.loading {
                                        "Scanning..."
                                    } else {
                                        "↻ Refresh"
                                    },
                                    BtnKind::Secondary,
                                    false,
                                    refresh_disabled,
                                )
                                .when(!refresh_disabled, |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_active(cx);
                                    }))
                                }),
                            )
                            .when(module != GuiModule::Overview, |this_div| {
                                this_div.child(
                                    ui_button(
                                        "primary-action-btn",
                                        if self.state.action_running {
                                            "Running..."
                                        } else {
                                            module.primary_action_label()
                                        },
                                        BtnKind::Primary,
                                        false,
                                        !can_run,
                                    )
                                    .when(can_run, |b| {
                                        b.on_click(cx.listener(move |this, _, _, cx| {
                                            this.state.pending_action =
                                                this.state.build_pending_action(module);
                                            cx.notify();
                                        }))
                                    }),
                                )
                            }),
                    ),
            )
            .child(header_bottom)
    }

    #[allow(clippy::too_many_lines)]
    fn render_overview(&self, cx: &mut Context<Self>) -> Div {
        let reclaimable = self.state.clean_meta.total_reclaimable_bytes;
        let clean_loading = self.state.module(GuiModule::Clean).loading;
        let (_, update_warn, _, _) = self.state.module(GuiModule::Update).status_counts();
        let update_loading = self.state.module(GuiModule::Update).loading;
        let (doc_ok, doc_warn, _, doc_err) = self.state.module(GuiModule::Doctor).status_counts();
        let doc_loading = self.state.module(GuiModule::Doctor).loading;
        let (_, tweak_warn, _, _) = self.state.module(GuiModule::Tweaks).status_counts();
        let snap_count = self.state.backup_meta.snapshots.len();

        let cards = div()
            .flex()
            .w_full()
            .gap_3()
            .child(self.overview_card(
                "card-clean",
                "RECLAIMABLE",
                if clean_loading {
                    "Scanning...".into()
                } else {
                    format_bytes(reclaimable)
                },
                format!("Alaz {:?} profile", self.state.clean_meta.profile),
                if reclaimable > 0 {
                    STATUS_WARN
                } else {
                    STATUS_OK
                },
                if reclaimable > 0 {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                "Clean Now",
                self.state.build_pending_action(GuiModule::Clean).is_some(),
                GuiModule::Clean,
                cx,
            ))
            .child(self.overview_card(
                "card-update",
                "UPDATES",
                if update_loading {
                    "Checking...".into()
                } else if update_warn == 0 {
                    "Up to date".into()
                } else {
                    format!("{update_warn} pending")
                },
                "Brew, mise, npm, pnpm, Skills".into(),
                if update_warn > 0 {
                    STATUS_WARN
                } else {
                    STATUS_OK
                },
                if update_warn > 0 {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                "Update All",
                self.state.build_pending_action(GuiModule::Update).is_some(),
                GuiModule::Update,
                cx,
            ))
            .child(self.overview_card(
                "card-doctor",
                "SYSTEM HEALTH",
                if doc_loading {
                    "Checking...".into()
                } else if doc_err > 0 {
                    format!("{doc_err} errors")
                } else if doc_warn > 0 {
                    format!("{doc_warn} warnings")
                } else {
                    format!("{doc_ok} Healthy")
                },
                "Shims, Java, Starship, Podman".into(),
                if doc_err > 0 {
                    STATUS_ERR
                } else if doc_warn > 0 {
                    STATUS_WARN
                } else {
                    STATUS_OK
                },
                if doc_err > 0 || doc_warn > 0 {
                    BtnKind::Primary
                } else {
                    BtnKind::Secondary
                },
                "Run Auto-Fix",
                self.state.build_pending_action(GuiModule::Doctor).is_some(),
                GuiModule::Doctor,
                cx,
            ))
            .child(self.overview_card(
                "card-backup",
                "SNAPSHOTS",
                format!("{snap_count} saved"),
                format!("{tweak_warn} pending OS tweak(s)"),
                ACCENT_CYAN,
                BtnKind::Secondary,
                "Create Snapshot",
                self.state.build_pending_action(GuiModule::Backup).is_some(),
                GuiModule::Backup,
                cx,
            ));

        let lower = div()
            .flex()
            .flex_1()
            .w_full()
            .gap_4()
            .min_h_0()
            .min_w_0()
            .child(self.render_top_bloat_panel(cx))
            .child(self.render_recent_history_panel());

        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .p_5()
            .gap_4()
            .min_h_0()
            .min_w_0()
            .child(cards)
            .child(lower)
    }

    #[allow(clippy::too_many_arguments)]
    fn overview_card(
        &self,
        id: &'static str,
        title: &'static str,
        metric: String,
        caption: String,
        accent: u32,
        btn_kind: BtnKind,
        action_label: &'static str,
        can_act: bool,
        target_module: GuiModule,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let disabled = !can_act || self.state.action_running;
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .gap_2()
            .p_4()
            .rounded_lg()
            .bg(rgb(BG_CARD))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .cursor_pointer()
            .hover(|s| s.border_color(rgb(BORDER_STRONG)).bg(rgb(BG_SURFACE)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.set_module(target_module);
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_DIM))
                            .child(title),
                    )
                    .child(div().size(px(8.)).rounded_full().bg(rgb(accent))),
            )
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT_PRIMARY))
                    .child(metric),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .flex_1()
                    .child(caption),
            )
            .child(
                div().pt_2().child(
                    ui_button(
                        SharedString::from(format!("{id}-act")),
                        action_label,
                        btn_kind,
                        true,
                        disabled,
                    )
                    .w_full()
                    .when(!disabled, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.state.pending_action =
                                this.state.build_pending_action(target_module);
                            cx.notify();
                        }))
                    }),
                ),
            )
    }

    #[allow(clippy::too_many_lines)]
    fn render_top_bloat_panel(&self, cx: &mut Context<Self>) -> Div {
        let total = self.state.clean_meta.total_reclaimable_bytes.max(1);
        let clean_items = &self.state.module(GuiModule::Clean).items;

        let mut rows = div().flex().flex_col().gap_3().flex_1();
        let mut shown = 0;
        for item in clean_items {
            if item.id == "clean-total" {
                continue;
            }
            let bytes = self
                .state
                .clean_meta
                .rule_bytes
                .get(&item.id)
                .copied()
                .unwrap_or(0);
            if bytes == 0 {
                continue;
            }
            shown += 1;
            if shown > 6 {
                break;
            }
            #[allow(clippy::cast_precision_loss)]
            let pct = ((bytes as f32 / total as f32) * 100.0).clamp(4.0, 100.0);
            rows = rows.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(item.label.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(STATUS_WARN))
                                    .child(format_bytes(bytes)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(rgb(BG_CANVAS))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(ACCENT_AMBER))
                                    .w(gpui_kit::relative(pct / 100.0)),
                            ),
                    ),
            );
        }

        if shown == 0 {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(BG_CANVAS))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(div().size(px(8.)).rounded_full().bg(rgb(STATUS_OK)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("All caches are clean under the current Alaz profile."),
                    ),
            );
        }

        let current_profile = self.state.clean_meta.profile;
        let mut prof_row = div().flex().items_center().gap_1();
        for (prof, label) in [
            (CleanProfile::Safe, "Safe"),
            (CleanProfile::Developer, "Developer"),
            (CleanProfile::Deep, "Deep"),
        ] {
            let active = prof == current_profile;
            prof_row = prof_row.child(
                div()
                    .id(SharedString::from(format!("ov-prof-{label}")))
                    .px_2()
                    .py(px(3.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(if active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CANVAS)
                    })
                    .border_1()
                    .border_color(if active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_clean_profile(prof, cx);
                    }))
                    .child(label),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .p_4()
            .gap_4()
            .rounded_lg()
            .bg(rgb(BG_CARD))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("Top Disk Bloat (Alaz)"),
                    )
                    .child(
                        ui_button(
                            "open-clean-from-overview",
                            "Open Clean →",
                            BtnKind::Ghost,
                            true,
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.set_module(GuiModule::Clean);
                            cx.notify();
                        })),
                    ),
            )
            .child(rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_DIM))
                            .child("✓ Hard-whitelist active"),
                    )
                    .child(prof_row),
            )
    }

    fn render_recent_history_panel(&self) -> Div {
        let mut rows = div().flex().flex_col().gap_1().flex_1();
        if self.state.history.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_DIM))
                    .child("No operations recorded yet in ~/.local/state/kayra/history.log."),
            );
        } else {
            for entry in self.state.history.iter().take(9) {
                let color = match entry.status.as_str() {
                    "ok" => STATUS_OK,
                    "warn" => STATUS_WARN,
                    _ => STATUS_ERR,
                };
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_2()
                        .py(px(6.))
                        .rounded_md()
                        .hover(|s| s.bg(rgb(BG_ROW_HOVER)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(small_badge(entry.action.clone(), color))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(TEXT_MUTED))
                                        .min_w_0()
                                        .child(entry.details.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(rgb(TEXT_DIM))
                                .child(compact_timestamp(&entry.timestamp)),
                        ),
                );
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .p_4()
            .gap_3()
            .rounded_lg()
            .bg(rgb(BG_CARD))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("Recent Activity"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_DIM))
                            .child("history.log"),
                    ),
            )
            .child(rows)
    }

    #[allow(clippy::too_many_lines)]
    fn render_module_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let module = self.state.active_module;
        let mod_state = self.state.active();

        let mut left_controls = div().flex().items_center().gap_1();
        for filter in StatusFilter::ALL {
            let active = mod_state.status_filter == filter;
            left_controls = left_controls.child(
                div()
                    .id(SharedString::from(format!("flt-{}", filter.label())))
                    .px_2()
                    .py(px(4.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(if active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .border_1()
                    .border_color(if active {
                        rgb(ACCENT_CYAN)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if active {
                        rgb(TEXT_PRIMARY)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.active_mut().status_filter = filter;
                        cx.notify();
                    }))
                    .child(filter.label()),
            );
        }

        if module.supports_multi_select() {
            let clear_disabled = mod_state.checked_ids.is_empty();
            left_controls = left_controls
                .child(div().w(px(8.)))
                .child(
                    ui_button(
                        "select-actionable-btn",
                        "Select Actionable",
                        BtnKind::Ghost,
                        true,
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.active_mut().select_all_actionable();
                        cx.notify();
                    })),
                )
                .child(
                    ui_button(
                        "clear-selection-btn",
                        "Clear",
                        BtnKind::Ghost,
                        true,
                        clear_disabled,
                    )
                    .when(!clear_disabled, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| {
                            this.state.active_mut().clear_checked();
                            cx.notify();
                        }))
                    }),
                );
        }

        let right_controls = match module {
            GuiModule::Setup => self.render_setup_controls(cx),
            GuiModule::Clean => self.render_clean_controls(cx),
            GuiModule::Tweaks => self.render_tweaks_controls(cx),
            GuiModule::Backup => self.render_backup_controls(cx),
            _ => div(),
        };

        let mut bar = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_6()
            .py_2()
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .bg(rgb(BG_SIDEBAR))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(left_controls)
                    .child(right_controls),
            );

        if module == GuiModule::Setup && !self.state.setup_meta.categories.is_empty() {
            bar = bar.child(self.render_setup_category_chips(cx));
        }

        if module == GuiModule::Tweaks && !self.state.tweaks_meta.categories.is_empty() {
            bar = bar.child(self.render_tweaks_category_chips(cx));
        }

        bar
    }

    #[allow(clippy::too_many_lines)]
    fn render_setup_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap_2();

        for preset in &self.state.setup_meta.presets {
            let pid = preset.id.clone();
            let short_name = preset.name.clone();
            row = row.child(
                ui_button(
                    SharedString::from(format!("preset-pick-{pid}")),
                    short_name,
                    BtnKind::Ghost,
                    true,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let count = this.state.select_setup_preset(&pid);
                    this.state.push_log(format!(
                        "Selected {count} missing app(s) from preset '{pid}'."
                    ));
                    cx.notify();
                })),
            );
        }

        let foss_active = self.state.setup_meta.foss_only;
        row = row
            .child(
                div()
                    .id("setup-foss-toggle")
                    .px_2()
                    .py(px(4.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(if foss_active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .border_1()
                    .border_color(if foss_active {
                        rgb(STATUS_OK)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if foss_active {
                        rgb(STATUS_OK)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.setup_meta.foss_only = !this.state.setup_meta.foss_only;
                        cx.notify();
                    }))
                    .child("FOSS Only"),
            )
            .child(
                ui_button(
                    "setup-export-btn",
                    "Export YAML",
                    BtnKind::Secondary,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let setup_mod = this.state.module(GuiModule::Setup);
                    let ids: Vec<String> = if setup_mod.checked_ids.is_empty() {
                        setup_mod
                            .items
                            .iter()
                            .filter(|i| i.status == CheckStatus::Ok)
                            .map(|i| i.id.clone())
                            .collect()
                    } else {
                        setup_mod.checked_ids.iter().cloned().collect()
                    };
                    match backend::export_setup_selection(&ids) {
                        Ok(path) => this.state.push_log(format!(
                            "✓ Exported {} app(s) to {}",
                            ids.len(),
                            path.display()
                        )),
                        Err(err) => this.state.push_log(format!("✗ Export failed: {err}")),
                    }
                    this.state.log_open = true;
                    cx.notify();
                })),
            );

        row
    }

    fn render_setup_category_chips(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.state.setup_meta.selected_category.as_deref();
        let mut chips = div().flex().items_center().gap_1();

        let all_active = selected.is_none();
        chips = chips.child(
            div()
                .id("setup-cat-all")
                .px_2()
                .py(px(3.))
                .rounded_full()
                .cursor_pointer()
                .text_xs()
                .bg(if all_active {
                    rgb(BG_ROW_SELECTED)
                } else {
                    rgb(BG_CARD)
                })
                .text_color(if all_active {
                    rgb(ACCENT_AMBER)
                } else {
                    rgb(TEXT_MUTED)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.setup_meta.selected_category = None;
                    cx.notify();
                }))
                .child("All Categories"),
        );

        for cat in &self.state.setup_meta.categories {
            let is_active = selected == Some(cat.as_str());
            let cat_owned = cat.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("setup-cat-{cat}")))
                    .px_2()
                    .py(px(3.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_xs()
                    .bg(if is_active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .text_color(if is_active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.setup_meta.selected_category = Some(cat_owned.clone());
                        cx.notify();
                    }))
                    .child(cat.clone()),
            );
        }

        chips
    }

    fn render_clean_controls(&self, cx: &mut Context<Self>) -> Div {
        let current = self.state.clean_meta.profile;
        let profiles = [
            (CleanProfile::Safe, "Safe"),
            (CleanProfile::Developer, "Developer"),
            (CleanProfile::Deep, "Deep"),
        ];

        let mut switcher = div().flex().items_center().gap_1();
        for (profile, label) in profiles {
            let active = profile == current;
            switcher = switcher.child(
                div()
                    .id(SharedString::from(format!("prof-{label}")))
                    .px_2()
                    .py(px(4.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .bg(if active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .border_1()
                    .border_color(if active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_clean_profile(profile, cx);
                    }))
                    .child(label),
            );
        }

        div()
            .flex()
            .items_center()
            .gap_3()
            .child(small_badge(
                format!(
                    "Target: {}",
                    format_bytes(self.state.selected_clean_bytes())
                ),
                STATUS_WARN,
            ))
            .child(switcher)
    }

    fn render_tweaks_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap_2();
        if self.state.tweaks_meta.has_fda_blocked {
            row = row.child(
                ui_button(
                    "open-fda-toolbar-btn",
                    "Open Full Disk Access",
                    BtnKind::Secondary,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Err(err) = backend::open_fda_settings() {
                        this.state.push_log(format!("✗ {err}"));
                    } else {
                        this.state
                            .push_log("Opened System Settings → Full Disk Access.");
                    }
                    this.state.log_open = true;
                    cx.notify();
                })),
            );
        }
        if self.state.tweaks_meta.latest_backup_path.is_some() {
            let disabled = self.state.action_running;
            row = row.child(
                ui_button(
                    "revert-tweaks-btn",
                    "Revert Last Backup",
                    BtnKind::Secondary,
                    true,
                    disabled,
                )
                .when(!disabled, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        this.state.pending_action = this.state.build_revert_tweaks_action();
                        cx.notify();
                    }))
                }),
            );
        }
        row
    }

    fn render_tweaks_category_chips(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.state.tweaks_meta.selected_category.as_deref();
        let mut chips = div().flex().items_center().gap_1();

        let all_active = selected.is_none();
        chips = chips.child(
            div()
                .id("cat-all")
                .px_2()
                .py(px(3.))
                .rounded_full()
                .cursor_pointer()
                .text_xs()
                .bg(if all_active {
                    rgb(BG_ROW_SELECTED)
                } else {
                    rgb(BG_CARD)
                })
                .text_color(if all_active {
                    rgb(ACCENT_AMBER)
                } else {
                    rgb(TEXT_MUTED)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.state.tweaks_meta.selected_category = None;
                    cx.notify();
                }))
                .child("All"),
        );

        for cat in &self.state.tweaks_meta.categories {
            let is_active = selected == Some(cat.as_str());
            let cat_owned = cat.clone();
            chips = chips.child(
                div()
                    .id(SharedString::from(format!("cat-{cat}")))
                    .px_2()
                    .py(px(3.))
                    .rounded_full()
                    .cursor_pointer()
                    .text_xs()
                    .bg(if is_active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .text_color(if is_active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.tweaks_meta.selected_category = Some(cat_owned.clone());
                        cx.notify();
                    }))
                    .child(cat.clone()),
            );
        }

        chips
    }

    fn render_backup_controls(&self, cx: &mut Context<Self>) -> Div {
        let snap_count = self.state.backup_meta.snapshots.len();
        let verify_disabled = snap_count == 0 || self.state.action_running;
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(small_badge(
                format!("{snap_count} snapshot(s)"),
                ACCENT_CYAN,
            ))
            .child(
                ui_button(
                    "verify-backup-btn",
                    "Verify Latest",
                    BtnKind::Secondary,
                    true,
                    verify_disabled,
                )
                .when(!verify_disabled, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        this.state.pending_action = this.state.build_verify_backup_action();
                        cx.notify();
                    }))
                }),
            )
    }

    fn render_master_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let module = self.state.active_module;
        let mod_state = self.state.active();

        if mod_state.loading {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(rgb(TEXT_MUTED))
                .child(format!("Scanning {}...", module.title()))
                .into_any_element();
        }

        if let Some(err) = &mod_state.error {
            return div()
                .flex()
                .flex_1()
                .p_6()
                .child(
                    div()
                        .w_full()
                        .p_4()
                        .rounded_md()
                        .bg(rgb(BG_CARD))
                        .border_1()
                        .border_color(rgb(STATUS_ERR))
                        .text_sm()
                        .text_color(rgb(STATUS_ERR))
                        .child(format!("Error loading {}: {err}", module.title())),
                )
                .into_any_element();
        }

        let filtered = self.state.filtered_items(module);
        if filtered.is_empty() {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(rgb(TEXT_DIM))
                .child("No items match the current filter.")
                .into_any_element();
        }

        let multi = module.supports_multi_select();
        let mut list = div()
            .id("master-list-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .p_3()
            .gap_1();

        for (orig_idx, item) in filtered {
            let is_selected = mod_state.selected_index == Some(orig_idx);
            let is_checked = mod_state.checked_ids.contains(&item.id);
            list = list.child(self.render_item_row(
                module,
                orig_idx,
                item,
                is_selected,
                is_checked,
                multi,
                cx,
            ));
        }

        list.into_any_element()
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn render_item_row(
        &self,
        module: GuiModule,
        idx: usize,
        item: &DiagnosticItem,
        is_selected: bool,
        is_checked: bool,
        multi: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let color = status_color(item.status);
        let item_id = item.id.clone();

        let mut left = div().flex().items_center().gap_3().flex_1().min_w_0();

        if multi {
            let check_id = item_id.clone();
            left = left.child(
                div()
                    .id(SharedString::from(format!("chk-{idx}")))
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded_sm()
                    .border_1()
                    .border_color(if is_checked {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BORDER_STRONG)
                    })
                    .bg(if is_checked {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BG_CANVAS)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(BG_CANVAS))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.active_mut().toggle_checked(&check_id);
                        cx.notify();
                    }))
                    .child(if is_checked { "✓" } else { "" }),
            );
        }

        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT_PRIMARY))
                    .child(item.label.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .child(item.message.clone()),
            );

        if module == GuiModule::Clean {
            let bytes = self
                .state
                .clean_meta
                .rule_bytes
                .get(&item.id)
                .copied()
                .unwrap_or(0);
            if bytes > 0 {
                let total = self.state.clean_meta.total_reclaimable_bytes.max(1);
                #[allow(clippy::cast_precision_loss)]
                let ratio = (bytes as f32 / total as f32).clamp(0.03, 1.0);
                body = body.child(
                    div()
                        .mt_1()
                        .w_full()
                        .h(px(4.))
                        .rounded_full()
                        .bg(rgb(BG_CANVAS))
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(ACCENT_AMBER))
                                .w(gpui_kit::relative(ratio)),
                        ),
                );
            }
        }

        left = left
            .child(
                div()
                    .size(px(22.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgba(status_tint(item.status)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(color))
                    .child(status_glyph(item.status)),
            )
            .child(body);

        let mut right = div().flex().items_center().gap_2().flex_shrink_0();
        if module == GuiModule::Setup
            && let Some(app) = self.state.setup_meta.apps.get(&item.id)
        {
            if app.foss {
                right = right.child(small_badge("FOSS", STATUS_OK));
            }
            right = right.child(small_badge(app.kind.label(), ACCENT_CYAN));
        }
        if module == GuiModule::Clean
            && let Some(risk) = self.state.clean_meta.rule_risks.get(&item.id).copied()
        {
            right = right.child(small_badge(risk_label(risk), risk_color(risk)));
        }

        if item.status == CheckStatus::Warn
            && matches!(
                module,
                GuiModule::Setup | GuiModule::Update | GuiModule::Clean | GuiModule::Tweaks
            )
        {
            let quick_label = match module {
                GuiModule::Setup => "Install",
                GuiModule::Clean => "Clean",
                GuiModule::Update => "Update",
                _ => "Apply",
            };
            let item_clone = item.clone();
            let disabled = self.state.action_running;
            right = right.child(
                ui_button(
                    SharedString::from(format!("row-act-{idx}")),
                    quick_label,
                    BtnKind::Secondary,
                    true,
                    disabled,
                )
                .when(!disabled, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.state.pending_action =
                            this.state.build_single_item_action(module, &item_clone);
                        cx.notify();
                    }))
                }),
            );
        }

        div()
            .id(SharedString::from(format!("row-{idx}")))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py(px(10.))
            .rounded_md()
            .cursor_pointer()
            .bg(if is_selected {
                rgb(BG_ROW_SELECTED)
            } else {
                rgb(BG_CANVAS)
            })
            .border_1()
            .border_color(if is_selected {
                rgb(ACCENT_CYAN)
            } else {
                rgb(BG_CANVAS)
            })
            .hover(|s| s.bg(rgb(BG_ROW_HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.active_mut().select(idx);
                cx.notify();
            }))
            .child(left)
            .child(right)
    }

    #[allow(clippy::too_many_lines)]
    fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let module = self.state.active_module;
        let selected = self.state.active().selected_item();

        let mut panel = div()
            .id("inspector-scroll")
            .flex()
            .flex_col()
            .w(px(360.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(BG_CARD))
            .border_l_1()
            .border_color(rgb(BORDER_SUBTLE))
            .p_5()
            .gap_4();

        panel = panel.child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT_DIM))
                .child("INSPECTOR"),
        );

        let Some(item) = selected else {
            return panel.child(
                div()
                    .text_sm()
                    .text_color(rgb(TEXT_MUTED))
                    .child("Select an item from the list to inspect details and remediation."),
            );
        };

        let color = status_color(item.status);
        panel = panel
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(item.label.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(small_badge(status_label(item.status), color))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_DIM))
                                    .child(item.id.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(BG_CANVAS))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(div().text_xs().text_color(rgb(TEXT_DIM)).child("DETAILS"))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(item.message.clone()),
                    ),
            );

        if module == GuiModule::Setup
            && let Some(app) = self.state.setup_meta.apps.get(&item.id)
        {
            panel = panel.child(Self::render_setup_app_details(app));
        }

        if module == GuiModule::Tweaks
            && item.status == CheckStatus::Skipped
            && item.message.contains("Full Disk Access")
        {
            panel = panel.child(
                ui_button(
                    "open-fda-inspector-btn",
                    "Open Full Disk Access Settings",
                    BtnKind::Primary,
                    false,
                    false,
                )
                .w_full()
                .on_click(cx.listener(|this, _, _, cx| {
                    let _ = backend::open_fda_settings();
                    this.state
                        .push_log("Opened System Settings → Full Disk Access.");
                    this.state.log_open = true;
                    cx.notify();
                })),
            );
        }

        if module == GuiModule::Backup {
            panel = panel.child(self.render_backup_snapshots_list());
        }

        if let Some(fix) = &item.remediation {
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .bg(rgb(BG_CANVAS))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT_AMBER))
                            .child("CLI REMEDIATION"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(fix.clone()),
                    ),
            );
        }

        panel
    }

    fn render_setup_app_details(app: &otuken_core::model::AppEntry) -> Div {
        let pkg_spec = match &app.version {
            Some(ver) => format!("{}@{ver}", app.package),
            None => app.package.clone(),
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .bg(rgb(BG_CANVAS))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_DIM))
                    .child("CATALOG METADATA"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_MUTED))
                            .child("Category"),
                    )
                    .child(small_badge(app.category.clone(), ACCENT_AMBER)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(rgb(TEXT_MUTED)).child("Manager"))
                    .child(small_badge(app.kind.label(), ACCENT_CYAN)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(rgb(TEXT_MUTED)).child("Package"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(pkg_spec),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(rgb(TEXT_MUTED)).child("License"))
                    .child(small_badge(
                        if app.foss {
                            "Open Source (FOSS)"
                        } else {
                            "Proprietary"
                        },
                        if app.foss { STATUS_OK } else { TEXT_MUTED },
                    )),
            )
    }

    fn render_backup_snapshots_list(&self) -> Div {
        let mut box_div = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded_md()
            .bg(rgb(BG_CANVAS))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT_DIM))
                    .child(format!(
                        "SAVED SNAPSHOTS ({})",
                        self.state.backup_meta.backup_root.display()
                    )),
            );

        if self.state.backup_meta.snapshots.is_empty() {
            box_div = box_div.child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .child("No snapshots created yet. Click 'Create Snapshot' above."),
            );
        } else {
            for snap in self.state.backup_meta.snapshots.iter().take(6) {
                let name = snap
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("snapshot")
                    .to_string();
                box_div = box_div.child(
                    div()
                        .text_xs()
                        .text_color(rgb(TEXT_PRIMARY))
                        .child(format!("• {name}")),
                );
            }
        }
        box_div
    }

    fn render_log_drawer(&self, cx: &mut Context<Self>) -> Div {
        let mut lines = div()
            .id("log-drawer-scroll")
            .flex()
            .flex_col()
            .gap(px(2.))
            .flex_1()
            .overflow_y_scroll();

        if self.state.log_lines.is_empty() {
            lines = lines.child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_DIM))
                    .child("Ready. Live command output streams here during execution."),
            );
        } else {
            for line in self.state.log_lines.iter().rev().take(40).rev() {
                lines = lines.child(
                    div()
                        .text_xs()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(line.clone()),
                );
            }
        }

        let clear_disabled = self.state.log_lines.is_empty();
        div()
            .flex()
            .flex_col()
            .h(px(164.))
            .bg(rgb(BG_SIDEBAR))
            .border_t_1()
            .border_color(rgb(BORDER_SUBTLE))
            .px_4()
            .py_2()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if self.state.action_running {
                                rgb(ACCENT_AMBER)
                            } else {
                                rgb(TEXT_DIM)
                            })
                            .child(if self.state.action_running {
                                "● ACTIVITY LOG (STREAMING LIVE...)"
                            } else {
                                "ACTIVITY LOG"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                ui_button(
                                    "clear-log-btn",
                                    "Clear",
                                    BtnKind::Ghost,
                                    true,
                                    clear_disabled,
                                )
                                .when(!clear_disabled, |b| {
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.state.log_lines.clear();
                                        cx.notify();
                                    }))
                                }),
                            )
                            .child(
                                ui_button("hide-log-btn", "Hide", BtnKind::Ghost, true, false)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.log_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(lines)
    }

    fn render_confirm_modal(action: &PendingAction, cx: &mut Context<Self>) -> Div {
        let targets_preview = if action.targets.is_empty() {
            String::new()
        } else {
            format!("Targets: {}", action.targets.join(", "))
        };

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(rgba(0x0000_00b8))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(500.))
                    .p_6()
                    .rounded_lg()
                    .bg(rgb(BG_CARD))
                    .border_1()
                    .border_color(rgb(ACCENT_AMBER))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child(action.title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(action.description.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(ACCENT_CYAN))
                            .child(targets_preview),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .pt_2()
                            .child(
                                ui_button(
                                    "modal-cancel-btn",
                                    "Cancel",
                                    BtnKind::Secondary,
                                    false,
                                    false,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.state.pending_action = None;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                ui_button(
                                    "modal-confirm-btn",
                                    "Confirm & Run",
                                    BtnKind::Primary,
                                    false,
                                    false,
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.confirm_and_run_action(cx);
                                    },
                                )),
                            ),
                    ),
            )
    }
    #[allow(clippy::too_many_lines)]
    fn render_setup_workspace(&self, cx: &mut Context<Self>) -> Div {
        let setup_mod = self.state.module(GuiModule::Setup);

        let body = if setup_mod.loading {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(rgb(TEXT_MUTED))
                .child("Scanning installed Homebrew packages & mise runtimes...")
        } else if let Some(err) = &setup_mod.error {
            div().flex().flex_1().p_6().child(
                div()
                    .w_full()
                    .p_4()
                    .rounded_md()
                    .bg(rgb(BG_CARD))
                    .border_1()
                    .border_color(rgb(STATUS_ERR))
                    .text_sm()
                    .text_color(rgb(STATUS_ERR))
                    .child(format!("Error loading Setup catalog: {err}")),
            )
        } else {
            let mut grid = div()
                .id("setup-grid-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .p_4()
                .gap_3();

            let cats = &self.state.setup_meta.categories;
            for chunk in cats.chunks(3) {
                let mut row = div().flex().w_full().gap_3().min_w_0();
                for cat in chunk {
                    row = row.child(self.render_setup_category_card(cat, cx));
                }
                grid = grid.child(row);
            }

            div().flex().flex_1().min_h_0().min_w_0().child(grid)
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(self.render_setup_preset_bar(cx))
            .child(body)
            .child(self.render_setup_detail_bar())
    }

    #[allow(clippy::too_many_lines)]
    fn render_setup_preset_bar(&self, cx: &mut Context<Self>) -> Div {
        let active_preset = self.state.setup_meta.active_preset_id.as_deref();
        let mut left = div().flex().items_center().gap_2().flex_wrap();

        for preset in &self.state.setup_meta.presets {
            let is_active = active_preset == Some(preset.id.as_str());
            let pid = preset.id.clone();
            let pname = preset.name.clone();
            left = left.child(
                div()
                    .id(SharedString::from(format!("preset-pill-{pid}")))
                    .px_3()
                    .py(px(5.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(if is_active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .border_1()
                    .border_color(if is_active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if is_active {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(TEXT_SECONDARY)
                    })
                    .hover(|s| {
                        s.border_color(rgb(ACCENT_AMBER))
                            .text_color(rgb(TEXT_PRIMARY))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let count = this.state.select_setup_preset(&pid);
                        this.state.push_log(format!(
                            "Preset '{pid}' active ({count} missing app(s) selected)."
                        ));
                        cx.notify();
                    }))
                    .child(pname),
            );
        }

        let foss_active = self.state.setup_meta.foss_only;
        let clear_disabled = self.state.module(GuiModule::Setup).checked_ids.is_empty();
        let right = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .id("setup-grid-foss-toggle")
                    .px_2()
                    .py(px(5.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(if foss_active {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgb(BG_CARD)
                    })
                    .border_1()
                    .border_color(if foss_active {
                        rgb(STATUS_OK)
                    } else {
                        rgb(BORDER_SUBTLE)
                    })
                    .text_color(if foss_active {
                        rgb(STATUS_OK)
                    } else {
                        rgb(TEXT_MUTED)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.setup_meta.foss_only = !this.state.setup_meta.foss_only;
                        cx.notify();
                    }))
                    .child("FOSS"),
            )
            .child(
                ui_button(
                    "setup-save-preset-btn",
                    "+ Save Preset",
                    BtnKind::Secondary,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(bundle) = this.state.build_new_custom_preset() {
                        let name = bundle.name.clone();
                        let id = bundle.id.clone();
                        match backend::save_user_custom_preset(bundle.clone()) {
                            Ok(path) => {
                                this.state.setup_meta.presets.push(bundle);
                                this.state.setup_meta.active_preset_id = Some(id);
                                this.state.push_log(format!(
                                    "✓ Saved custom preset '{name}' to {}",
                                    path.display()
                                ));
                            }
                            Err(err) => {
                                this.state
                                    .push_log(format!("✗ Failed to save custom preset: {err}"));
                            }
                        }
                        this.state.log_open = true;
                        cx.notify();
                    }
                })),
            )
            .child(
                ui_button(
                    "setup-grid-export-btn",
                    "Export",
                    BtnKind::Ghost,
                    true,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let setup_mod = this.state.module(GuiModule::Setup);
                    let ids: Vec<String> = if setup_mod.checked_ids.is_empty() {
                        setup_mod
                            .items
                            .iter()
                            .filter(|i| i.status == CheckStatus::Ok)
                            .map(|i| i.id.clone())
                            .collect()
                    } else {
                        setup_mod.checked_ids.iter().cloned().collect()
                    };
                    match backend::export_setup_selection(&ids) {
                        Ok(path) => this.state.push_log(format!(
                            "✓ Exported {} app(s) to {}",
                            ids.len(),
                            path.display()
                        )),
                        Err(err) => this.state.push_log(format!("✗ Export failed: {err}")),
                    }
                    this.state.log_open = true;
                    cx.notify();
                })),
            )
            .child(
                ui_button(
                    "setup-grid-clear-btn",
                    "Clear",
                    BtnKind::Ghost,
                    true,
                    clear_disabled,
                )
                .when(!clear_disabled, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| {
                        this.state.setup_meta.active_preset_id = None;
                        this.state.modules[GuiModule::Setup.index()].clear_checked();
                        cx.notify();
                    }))
                }),
            );

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_6()
            .py_2()
            .bg(rgb(BG_SIDEBAR))
            .border_b_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(left)
            .child(right)
    }

    #[allow(clippy::too_many_lines)]
    fn render_setup_category_card(&self, category: &str, cx: &mut Context<Self>) -> Div {
        let setup_mod = self.state.module(GuiModule::Setup);
        let foss_only = self.state.setup_meta.foss_only;
        let all_selected = self.state.is_setup_category_selected(category);

        let mut installed_count = 0_usize;
        let mut total_count = 0_usize;
        let mut rows = div().flex().flex_col().gap(px(2.));

        for (idx, item) in setup_mod.items.iter().enumerate() {
            let Some(app) = self.state.setup_meta.apps.get(&item.id) else {
                continue;
            };
            if app.category != category {
                continue;
            }
            if foss_only && !app.foss {
                continue;
            }
            total_count += 1;
            let is_installed = item.status == CheckStatus::Ok;
            if is_installed {
                installed_count += 1;
            }
            let is_checked = setup_mod.checked_ids.contains(&item.id);
            let is_focused = setup_mod.selected_index == Some(idx);
            let app_id = item.id.clone();

            let marker = if is_installed {
                div()
                    .size(px(15.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(rgba(status_tint(CheckStatus::Ok)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(STATUS_OK))
                    .child("✓")
            } else {
                div()
                    .size(px(15.))
                    .flex_shrink_0()
                    .rounded_sm()
                    .border_1()
                    .border_color(if is_checked {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BORDER_STRONG)
                    })
                    .bg(if is_checked {
                        rgb(ACCENT_AMBER)
                    } else {
                        rgb(BG_CANVAS)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(BG_CANVAS))
                    .child(if is_checked { "✓" } else { "" })
            };

            rows = rows.child(
                div()
                    .id(SharedString::from(format!("setup-app-{idx}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py(px(5.))
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if is_focused {
                        rgb(BG_ROW_SELECTED)
                    } else {
                        rgba(0x0000_0000)
                    })
                    .hover(|s| s.bg(rgb(BG_ROW_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.modules[GuiModule::Setup.index()].select(idx);
                        if !is_installed {
                            this.state.setup_meta.active_preset_id = None;
                            this.state.modules[GuiModule::Setup.index()].toggle_checked(&app_id);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .flex_1()
                            .child(marker)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(if is_checked {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_installed {
                                        rgb(TEXT_MUTED)
                                    } else {
                                        rgb(TEXT_PRIMARY)
                                    })
                                    .child(app.name.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .when(app.foss, |d| {
                                d.child(div().size(px(5.)).rounded_full().bg(rgb(STATUS_OK)))
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_DIM))
                                    .child(app.kind.label()),
                            ),
                    ),
            );
        }

        let cat_owned = category.to_string();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_2()
            .rounded_lg()
            .bg(rgb(BG_CARD))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pb_2()
                    .border_b_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(crate::state::SetupMeta::category_title(category)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_DIM))
                                    .child(format!("{installed_count}/{total_count}")),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("cat-toggle-{category}")))
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if all_selected {
                                rgb(BG_ROW_SELECTED)
                            } else {
                                rgb(BG_CANVAS)
                            })
                            .text_color(if all_selected {
                                rgb(ACCENT_AMBER)
                            } else {
                                rgb(TEXT_MUTED)
                            })
                            .hover(|s| s.text_color(rgb(ACCENT_AMBER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.toggle_setup_category(&cat_owned);
                                cx.notify();
                            }))
                            .child(if all_selected { "None" } else { "All" }),
                    ),
            )
            .child(rows)
    }

    fn render_setup_detail_bar(&self) -> Div {
        let setup_mod = self.state.module(GuiModule::Setup);
        let text = if let Some(item) = setup_mod.selected_item() {
            if let Some(app) = self.state.setup_meta.apps.get(&item.id) {
                let cmd = item
                    .remediation
                    .as_deref()
                    .unwrap_or("Already installed on this Mac");
                format!("{} — {}  ·  {}", app.name, app.description, cmd)
            } else {
                format!("{} — {}", item.label, item.message)
            }
        } else {
            "Click any app to toggle selection, click a category 'All' button, or choose a preset above."
                .into()
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_6()
            .py_2()
            .bg(rgb(BG_SIDEBAR))
            .border_t_1()
            .border_color(rgb(BORDER_SUBTLE))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_MUTED))
                    .min_w_0()
                    .child(text),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(rgb(TEXT_DIM))
                    .child("● Green dot = FOSS"),
            )
    }
}

impl Render for KayraApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.state.active_module;

        let mut main_area = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .min_w_0()
            .bg(rgb(BG_CANVAS));

        if let Some(check) = &self.state.release_check
            && check.update_available
            && !self.state.update_banner_dismissed
        {
            main_area = main_area.child(self.render_update_banner(check, cx));
        }

        main_area = main_area.child(self.render_header(cx));

        if active == GuiModule::Overview {
            main_area = main_area.child(self.render_overview(cx));
        } else if active == GuiModule::Setup {
            main_area = main_area.child(self.render_setup_workspace(cx));
        } else {
            main_area = main_area.child(self.render_module_toolbar(cx)).child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.render_master_list(cx))
                    .child(self.render_inspector(cx)),
            );
        }

        if self.state.log_open {
            main_area = main_area.child(self.render_log_drawer(cx));
        }

        let mut root = div()
            .relative()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .flex()
            .size_full()
            .bg(rgba(0x0b0e_14eb))
            .text_color(rgb(TEXT_PRIMARY))
            .child(self.render_sidebar(cx))
            .child(main_area);

        if let Some(action) = &self.state.pending_action {
            root = root.child(Self::render_confirm_modal(action, cx));
        }

        root
    }
}
