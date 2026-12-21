//! Interactive 6-tab TUI for Kayra (`Setup | Update | Clean | Doctor | Backup | Tweaks`).

use std::collections::BTreeSet;
use std::io::{self, Write};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use otuken_core::model::{CheckStatus, DiagnosticItem, ModuleReport, PlatformInfo};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Padding, Paragraph, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Tabs, Wrap,
};
use ratatui::{Frame, Terminal};

const TAB_TITLES: [&str; 6] = [
    "1 Setup", "2 Update", "3 Clean", "4 Doctor", "5 Backup", "6 Tweaks",
];

const TAB_SUBTITLES: [&str; 6] = [
    "Declarative developer environment presets (Homebrew + mise)",
    "Parallel updater across Homebrew, mise, npm, pnpm, CocoaPods, VS Code & Skills",
    "Whitelist-protected Alaz cache scanner (Space to select Safe rules, Enter to apply)",
    "Environment health checks (CLI tools, macOS GUI shims, Starship cache)",
    "Dotfiles & toolchain inventory snapshot preview",
    "Backup-first, reversible OS tweaks (Space to multi-select, Enter to apply)",
];

/// Identifier for each of the 6 Kayra TUI modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabKind {
    Setup = 0,
    Update = 1,
    Clean = 2,
    Doctor = 3,
    Backup = 4,
    Tweaks = 5,
}

impl TabKind {
    pub const ALL: [Self; 6] = [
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
    pub const fn from_index(index: usize) -> Self {
        match index % 6 {
            0 => Self::Setup,
            1 => Self::Update,
            2 => Self::Clean,
            3 => Self::Doctor,
            4 => Self::Backup,
            _ => Self::Tweaks,
        }
    }

    #[must_use]
    pub const fn supports_multi_select(self) -> bool {
        matches!(self, Self::Update | Self::Clean | Self::Tweaks)
    }
}

/// Interactive action triggered from the TUI after user confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    ApplySetup { preset_id: String },
    ApplyUpdate { sections: Vec<String> },
    ApplyCleanSafe { rule_ids: Vec<String> },
    RunDoctor { fix: bool },
    RunBackupDryRun,
    ApplyTweaks { only: Option<String> },
}

/// Result of an asynchronous background load for a single tab.
#[derive(Debug, Clone)]
pub struct TabLoadResult {
    pub tab: TabKind,
    pub report: std::result::Result<ModuleReport, String>,
}

/// Host bridge connecting `kayra-tui` to the workspace module runners.
pub trait TuiHost: Send + Sync {
    /// Trigger non-blocking background data loading for `tab`, sending the result to `tx`.
    fn load_tab(&self, tab: TabKind, tx: mpsc::Sender<TabLoadResult>);

    /// Execute an interactive action while the TUI has suspended raw mode and alternate screen.
    fn execute_interactive(&self, action: &TuiAction) -> Result<()>;
}

#[derive(Debug, Clone)]
struct TabState {
    loading: bool,
    error: Option<String>,
    items: Vec<DiagnosticItem>,
    selected: usize,
    checked: BTreeSet<String>,
}

impl Default for TabState {
    fn default() -> Self {
        Self {
            loading: true,
            error: None,
            items: Vec::new(),
            selected: 0,
            checked: BTreeSet::new(),
        }
    }
}

impl TabState {
    fn apply_load_result(&mut self, result: std::result::Result<ModuleReport, String>) {
        self.loading = false;
        match result {
            Ok(report) => {
                self.error = None;
                self.items = report.items;
                if self.items.is_empty() {
                    self.selected = 0;
                } else if self.selected >= self.items.len() {
                    self.selected = self.items.len() - 1;
                }
                let valid_ids: BTreeSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
                self.checked.retain(|id| valid_ids.contains(id.as_str()));
            }
            Err(err) => {
                self.error = Some(err);
            }
        }
    }

    fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.selected = (self.selected + 1) % self.items.len();
        }
    }

    fn select_prev(&mut self) {
        if !self.items.is_empty() {
            self.selected = (self.selected + self.items.len() - 1) % self.items.len();
        }
    }

    fn toggle_selected(&mut self) {
        if let Some(item) = self.items.get(self.selected)
            && !self.checked.remove(&item.id)
        {
            self.checked.insert(item.id.clone());
        }
    }

    fn current_item(&self) -> Option<&DiagnosticItem> {
        self.items.get(self.selected)
    }

    fn selected_or_pending_ids(&self) -> Vec<String> {
        if !self.checked.is_empty() {
            return self.checked.iter().cloned().collect();
        }
        if let Some(item) = self.current_item()
            && item.status == CheckStatus::Warn
        {
            return vec![item.id.clone()];
        }
        self.items
            .iter()
            .filter(|i| i.status == CheckStatus::Warn)
            .map(|i| i.id.clone())
            .collect()
    }

    fn status_counts(&self) -> (usize, usize, usize, usize) {
        let mut ok = 0;
        let mut warn = 0;
        let mut skipped = 0;
        let mut error = 0;
        for item in &self.items {
            match item.status {
                CheckStatus::Ok => ok += 1,
                CheckStatus::Warn => warn += 1,
                CheckStatus::Skipped => skipped += 1,
                CheckStatus::Error => error += 1,
            }
        }
        (ok, warn, skipped, error)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfirmModal {
    title: String,
    message: String,
    action: TuiAction,
}

#[derive(Debug)]
struct AppState {
    platform: PlatformInfo,
    active_tab: TabKind,
    tabs: [TabState; 6],
    modal: Option<ConfirmModal>,
    status_message: String,
    should_quit: bool,
}

impl AppState {
    fn new(platform: PlatformInfo) -> Self {
        Self {
            platform,
            active_tab: TabKind::Setup,
            tabs: std::array::from_fn(|_| TabState::default()),
            modal: None,
            status_message: "Loading live module data...".into(),
            should_quit: false,
        }
    }

    fn active_state(&self) -> &TabState {
        &self.tabs[self.active_tab.index()]
    }

    fn active_state_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab.index()]
    }

    fn next_tab(&mut self) {
        self.active_tab = TabKind::from_index(self.active_tab.index() + 1);
    }

    fn prev_tab(&mut self) {
        self.active_tab = TabKind::from_index(self.active_tab.index() + TAB_TITLES.len() - 1);
    }

    fn select_tab(&mut self, tab: TabKind) {
        self.active_tab = tab;
    }

    fn apply_load(&mut self, result: TabLoadResult) {
        let tab = result.tab;
        let ok = result.report.is_ok();
        self.tabs[tab.index()].apply_load_result(result.report);
        self.status_message = if ok {
            format!("Loaded {}", TAB_TITLES[tab.index()])
        } else {
            format!("Failed to load {}", TAB_TITLES[tab.index()])
        };
    }

    fn open_action_modal(&mut self) {
        let tab = self.active_tab;
        let state = &self.tabs[tab.index()];
        if state.loading {
            self.status_message = "Wait for current tab to finish loading...".into();
            return;
        }

        let modal = match tab {
            TabKind::Setup => {
                let Some(item) = state.current_item() else {
                    self.status_message = "No preset selected".into();
                    return;
                };
                ConfirmModal {
                    title: " Confirm Setup Apply ".into(),
                    message: format!(
                        "Apply preset '{}' ({})?\n\nAlready-installed packages are skipped automatically.\nTUI raw mode will suspend for native output & sudo prompts.",
                        item.id, item.label
                    ),
                    action: TuiAction::ApplySetup {
                        preset_id: item.id.clone(),
                    },
                }
            }
            TabKind::Update => {
                let sections = state.selected_or_pending_ids();
                if sections.is_empty() {
                    self.status_message =
                        "No pending updates selected or available (press 'r' to refresh)".into();
                    return;
                }
                ConfirmModal {
                    title: " Confirm Update Apply ".into(),
                    message: format!(
                        "Run `kayra update --apply` for: {}?\n\nTUI raw mode will suspend so native output & sudo password prompts work cleanly.",
                        sections.join(", ")
                    ),
                    action: TuiAction::ApplyUpdate { sections },
                }
            }
            TabKind::Clean => {
                let rule_ids: Vec<String> = state
                    .selected_or_pending_ids()
                    .into_iter()
                    .filter(|id| id != "clean-total")
                    .collect();
                if rule_ids.is_empty() {
                    self.status_message =
                        "No reclaimable Safe caches selected or found (press 'r' to refresh)"
                            .into();
                    return;
                }
                ConfirmModal {
                    title: " Confirm Safe Clean (Alaz) ".into(),
                    message: format!(
                        "Remove zero-risk auto-rebuildable cache(s): {}?\n\nHard whitelist is strictly enforced. For Developer/Deep profiles or --backup-to, use `kayra clean` CLI.",
                        rule_ids.join(", ")
                    ),
                    action: TuiAction::ApplyCleanSafe { rule_ids },
                }
            }
            TabKind::Doctor => Self::doctor_modal(state),
            TabKind::Backup => ConfirmModal {
                title: " Confirm Backup Preview ".into(),
                message: "Run `kayra backup --dry-run` preview in terminal output?".into(),
                action: TuiAction::RunBackupDryRun,
            },
            TabKind::Tweaks => {
                let targets = state.selected_or_pending_ids();
                if targets.is_empty() {
                    self.status_message =
                        "All accessible tweaks are already applied (press 'r' to refresh)".into();
                    return;
                }
                ConfirmModal {
                    title: " Confirm Tweaks Apply ".into(),
                    message: format!(
                        "Apply {} tweak(s): {}?\n\nA lossless JSON backup will be written to ~/.local/state/kayra/ before any change.\nUse `kayra tweaks --revert <backup>` to undo.",
                        targets.len(),
                        targets.join(", ")
                    ),
                    action: TuiAction::ApplyTweaks {
                        only: Some(targets.join(",")),
                    },
                }
            }
        };

        self.modal = Some(modal);
    }

    fn doctor_modal(state: &TabState) -> ConfirmModal {
        if state.items.iter().any(|i| i.status == CheckStatus::Warn) {
            ConfirmModal {
                title: " Confirm Doctor Auto-Fix ".into(),
                message: "Run `kayra doctor --fix` to safely repair missing GUI shims / Starship cache?\n\nExisting non-symlink binaries are never overwritten.".into(),
                action: TuiAction::RunDoctor { fix: true },
            }
        } else {
            ConfirmModal {
                title: " Confirm Doctor Check ".into(),
                message: "Run `kayra doctor` diagnostic summary in terminal output?".into(),
                action: TuiAction::RunDoctor { fix: false },
            }
        }
    }
}

/// Launch the interactive Kayra TUI wired to a live [`TuiHost`].
pub fn run(platform: PlatformInfo, host: &dyn TuiHost) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let mut state = AppState::new(platform);

    let (tx, rx) = mpsc::channel();
    for tab in TabKind::ALL {
        host.load_tab(tab, tx.clone());
    }

    let result = event_loop(&mut terminal, &mut state, host, &tx, &rx);

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();

    result
}

fn suspend_and_run(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    host: &dyn TuiHost,
    action: &TuiAction,
) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    let action_result = host.execute_interactive(action);
    if let Err(err) = &action_result {
        eprintln!("\n[kayra] action error: {err}");
    }
    print!("\nPress Enter to return to Kayra TUI...");
    let _ = io::stdout().flush();
    let mut dummy = String::new();
    let _ = io::stdin().read_line(&mut dummy);

    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen)?;
    terminal.clear()?;

    action_result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
    host: &dyn TuiHost,
    tx: &mpsc::Sender<TabLoadResult>,
    rx: &mpsc::Receiver<TabLoadResult>,
) -> Result<()> {
    while !state.should_quit {
        while let Ok(load) = rx.try_recv() {
            state.apply_load(load);
        }

        terminal.draw(|frame| draw_ui(frame, state))?;

        if event::poll(Duration::from_millis(80))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            if let Some(modal) = state.modal.clone() {
                match key.code {
                    KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                        state.modal = None;
                        let run_res = suspend_and_run(terminal, host, &modal.action);
                        state.status_message = match run_res {
                            Ok(()) => "Action completed — refreshing tab...".into(),
                            Err(err) => format!("Action failed: {err}"),
                        };
                        let active = state.active_tab;
                        state.tabs[active.index()].loading = true;
                        host.load_tab(active, tx.clone());
                    }
                    KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                        state.modal = None;
                        state.status_message = "Action cancelled".into();
                    }
                    _ => {}
                }
                continue;
            }

            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => state.should_quit = true,
                KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => state.next_tab(),
                KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => state.prev_tab(),
                KeyCode::Char('1') => state.select_tab(TabKind::Setup),
                KeyCode::Char('2') => state.select_tab(TabKind::Update),
                KeyCode::Char('3') => state.select_tab(TabKind::Clean),
                KeyCode::Char('4') => state.select_tab(TabKind::Doctor),
                KeyCode::Char('5') => state.select_tab(TabKind::Backup),
                KeyCode::Char('6') => state.select_tab(TabKind::Tweaks),
                KeyCode::Down | KeyCode::Char('j') => state.active_state_mut().select_next(),
                KeyCode::Up | KeyCode::Char('k') => state.active_state_mut().select_prev(),
                KeyCode::Char(' ') => {
                    if state.active_tab.supports_multi_select() {
                        state.active_state_mut().toggle_selected();
                    }
                }
                KeyCode::Char('r') => {
                    let active = state.active_tab;
                    state.tabs[active.index()].loading = true;
                    state.status_message = format!("Refreshing {}...", TAB_TITLES[active.index()]);
                    host.load_tab(active, tx.clone());
                }
                KeyCode::Enter => state.open_action_modal(),
                _ => {}
            }
        }
    }
    Ok(())
}

fn status_meta(status: CheckStatus) -> (&'static str, &'static str, Color) {
    match status {
        CheckStatus::Ok => ("✓", "OK", Color::Green),
        CheckStatus::Warn => ("●", "PENDING", Color::Yellow),
        CheckStatus::Error => ("✗", "ERROR", Color::Red),
        CheckStatus::Skipped => ("○", "SKIPPED", Color::DarkGray),
    }
}

fn draw_ui(frame: &mut Frame, state: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(frame.area());

    draw_header(frame, state, chunks[0]);
    draw_summary_strip(frame, state, chunks[1]);
    draw_main_area(frame, state, chunks[2]);
    draw_footer(frame, state, chunks[3]);

    if let Some(modal) = &state.modal {
        draw_modal(frame, modal);
    }
}

fn draw_header(frame: &mut Frame, state: &AppState, area: Rect) {
    let titles: Vec<Line> = TAB_TITLES
        .iter()
        .map(|t| {
            Line::from(Span::styled(
                format!(" {t} "),
                Style::default().fg(Color::Gray),
            ))
        })
        .collect();

    let header = Tabs::new(titles)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Cyan))
                .title(Line::from(vec![
                    Span::styled(
                        " ✦ Kayra ",
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            "· {} / {} ",
                            state.platform.os.as_str(),
                            state.platform.arch
                        ),
                        Style::default().fg(Color::DarkGray),
                    ),
                ])),
        )
        .divider(Span::styled("│", Style::default().fg(Color::DarkGray)))
        .select(state.active_tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );

    frame.render_widget(header, area);
}

fn draw_summary_strip(frame: &mut Frame, state: &AppState, area: Rect) {
    let tab_state = state.active_state();
    let (ok, warn, skipped, error) = tab_state.status_counts();

    let mut spans = vec![
        Span::styled(
            format!(" {} ", TAB_SUBTITLES[state.active_tab.index()]),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled(format!("✓ {ok}"), Style::default().fg(Color::Green)),
        Span::raw("  "),
        Span::styled(format!("● {warn}"), Style::default().fg(Color::Yellow)),
        Span::raw("  "),
        Span::styled(format!("○ {skipped}"), Style::default().fg(Color::DarkGray)),
    ];

    if error > 0 {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("✗ {error}"),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    }

    if !tab_state.checked.is_empty() {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("[{} selected]", tab_state.checked.len()),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_main_area(frame: &mut Frame, state: &AppState, area: Rect) {
    let panes = if area.width >= 96 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(area)
    };

    draw_list_pane(frame, state, panes[0]);
    draw_inspector_pane(frame, state, panes[1]);
}

fn build_list_item(item: &DiagnosticItem, multi: bool, checked: bool) -> ListItem<'static> {
    let (icon, _, color) = status_meta(item.status);
    let mut spans = Vec::new();
    if multi {
        spans.push(Span::styled(
            if checked { "◉ " } else { "◯ " },
            Style::default().fg(if checked {
                Color::Cyan
            } else {
                Color::DarkGray
            }),
        ));
    }
    spans.push(Span::styled(format!("{icon} "), Style::default().fg(color)));
    spans.push(Span::styled(
        item.label.clone(),
        Style::default().fg(Color::White),
    ));
    let msg_color = if item.status == CheckStatus::Warn {
        Color::Yellow
    } else {
        Color::DarkGray
    };
    spans.push(Span::styled(
        format!("  · {}", item.message),
        Style::default().fg(msg_color),
    ));
    ListItem::new(Line::from(spans))
}

fn draw_list_pane(frame: &mut Frame, state: &AppState, area: Rect) {
    let tab_state = state.active_state();
    let title = if tab_state.loading {
        format!(" {} · loading... ", TAB_TITLES[state.active_tab.index()])
    } else {
        format!(
            " {} ({}) ",
            TAB_TITLES[state.active_tab.index()],
            tab_state.items.len()
        )
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::horizontal(1))
        .title(Span::styled(
            title,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));

    if tab_state.loading && tab_state.items.is_empty() {
        let loading = Paragraph::new("Fetching live module status in the background...")
            .style(Style::default().fg(Color::Cyan))
            .block(block)
            .wrap(Wrap { trim: true });
        frame.render_widget(loading, area);
        return;
    }

    if let Some(err) = &tab_state.error {
        let err_widget = Paragraph::new(format!(
            "Error loading module:\n{err}\n\nPress [r] to retry."
        ))
        .style(Style::default().fg(Color::Red))
        .block(block)
        .wrap(Wrap { trim: true });
        frame.render_widget(err_widget, area);
        return;
    }

    let multi = state.active_tab.supports_multi_select();
    let list_items: Vec<ListItem> = tab_state
        .items
        .iter()
        .map(|item| build_list_item(item, multi, tab_state.checked.contains(&item.id)))
        .collect();

    let mut list_state = ListState::default();
    if !tab_state.items.is_empty() {
        list_state.select(Some(tab_state.selected));
    }

    let list = List::new(list_items)
        .block(block)
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▸ ");

    frame.render_stateful_widget(list, area, &mut list_state);

    if tab_state.items.len() > usize::from(area.height.saturating_sub(2)) {
        let mut scroll_state =
            ScrollbarState::new(tab_state.items.len()).position(tab_state.selected);
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None),
            area,
            &mut scroll_state,
        );
    }
}

fn draw_inspector_pane(frame: &mut Frame, state: &AppState, area: Rect) {
    let tab_state = state.active_state();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(1, 1, 1, 1))
        .title(Span::styled(" Details ", Style::default().fg(Color::Gray)));

    let Some(item) = tab_state.current_item() else {
        let empty = Paragraph::new("Select an item to inspect details.")
            .style(Style::default().fg(Color::DarkGray))
            .block(block);
        frame.render_widget(empty, area);
        return;
    };

    let (icon, status_label, color) = status_meta(item.status);
    let mut lines = vec![
        Line::from(Span::styled(
            item.label.clone(),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled("ID: ", Style::default().fg(Color::DarkGray)),
            Span::styled(item.id.clone(), Style::default().fg(Color::Cyan)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled("Status: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!(" {icon} {status_label} "),
                Style::default()
                    .fg(Color::Black)
                    .bg(color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Details",
            Style::default()
                .fg(Color::Gray)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::raw(item.message.clone())),
    ];

    if let Some(fix) = &item.remediation {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Command / Remediation",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            fix.clone(),
            Style::default().fg(Color::Cyan),
        )));
    }

    let inspector = Paragraph::new(lines).block(block).wrap(Wrap { trim: true });
    frame.render_widget(inspector, area);
}

fn keycap(key: &'static str, label: &'static str) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Gray)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {label}  "), Style::default().fg(Color::Gray)),
    ]
}

fn draw_footer(frame: &mut Frame, state: &AppState, area: Rect) {
    let mut spans = Vec::new();
    spans.extend(keycap("1-6", "Tabs"));
    spans.extend(keycap("↑↓", "Move"));
    if state.active_tab.supports_multi_select() {
        spans.extend(keycap("Space", "Toggle"));
    }
    spans.extend(keycap("Enter", "Apply"));
    spans.extend(keycap("r", "Refresh"));
    spans.extend(keycap("q", "Quit"));
    spans.push(Span::styled("│ ", Style::default().fg(Color::DarkGray)));
    spans.push(Span::styled(
        state.status_message.clone(),
        Style::default().fg(Color::Cyan),
    ));

    let footer = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(footer, area);
}

fn draw_modal(frame: &mut Frame, modal: &ConfirmModal) {
    let area = centered_rect(64, 38, frame.area());
    frame.render_widget(Clear, area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .padding(Padding::new(2, 2, 1, 1))
        .title(Span::styled(
            modal.title.as_str(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));

    let mut lines: Vec<Line> = modal
        .message
        .lines()
        .map(|l| Line::from(Span::raw(l.to_string())))
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(
            " y / Enter ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Confirm    "),
        Span::styled(
            " n / Esc ",
            Style::default()
                .fg(Color::White)
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" Cancel"),
    ]));

    let popup = Paragraph::new(lines)
        .alignment(Alignment::Left)
        .block(block)
        .wrap(Wrap { trim: true });
    frame.render_widget(popup, area);
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use otuken_core::model::PlatformKind;

    fn sample_platform() -> PlatformInfo {
        PlatformInfo {
            os: PlatformKind::MacOs,
            arch: "aarch64".into(),
            home_dir: None,
        }
    }

    fn sample_report(module: &str, items: Vec<DiagnosticItem>) -> ModuleReport {
        ModuleReport {
            module: module.into(),
            dry_run: true,
            platform: sample_platform(),
            items,
        }
    }

    #[test]
    fn tab_navigation_wraps_cleanly() {
        let mut app = AppState::new(sample_platform());
        assert_eq!(app.active_tab, TabKind::Setup);
        app.prev_tab();
        assert_eq!(app.active_tab, TabKind::Tweaks);
        app.next_tab();
        assert_eq!(app.active_tab, TabKind::Setup);
        app.select_tab(TabKind::Doctor);
        assert_eq!(app.active_tab, TabKind::Doctor);
    }

    #[test]
    fn list_navigation_toggle_and_modal_transitions_work() {
        let mut app = AppState::new(sample_platform());
        app.select_tab(TabKind::Update);
        app.apply_load(TabLoadResult {
            tab: TabKind::Update,
            report: Ok(sample_report(
                "update",
                vec![
                    DiagnosticItem {
                        id: "brew-formulae".into(),
                        label: "Homebrew Formulae".into(),
                        status: CheckStatus::Warn,
                        message: "2 update(s) available".into(),
                        remediation: None,
                    },
                    DiagnosticItem {
                        id: "mise".into(),
                        label: "mise Runtimes".into(),
                        status: CheckStatus::Warn,
                        message: "1 update(s) available".into(),
                        remediation: None,
                    },
                ],
            )),
        });

        assert!(!app.active_state().loading);
        assert_eq!(app.active_state().selected, 0);

        app.active_state_mut().toggle_selected();
        app.active_state_mut().select_next();
        assert_eq!(app.active_state().selected, 1);

        app.open_action_modal();
        let modal = app.modal.as_ref().expect("modal should open");
        assert_eq!(
            modal.action,
            TuiAction::ApplyUpdate {
                sections: vec!["brew-formulae".into()],
            }
        );

        app.modal = None;
        app.active_state_mut().select_prev();
        assert_eq!(app.active_state().selected, 0);
    }

    #[test]
    fn setup_modal_targets_highlighted_preset() {
        let mut app = AppState::new(sample_platform());
        app.apply_load(TabLoadResult {
            tab: TabKind::Setup,
            report: Ok(sample_report(
                "setup",
                vec![DiagnosticItem {
                    id: "minimal".into(),
                    label: "Minimal Core".into(),
                    status: CheckStatus::Ok,
                    message: "Fast shell".into(),
                    remediation: None,
                }],
            )),
        });

        app.open_action_modal();
        let modal = app.modal.as_ref().expect("setup modal should open");
        assert_eq!(
            modal.action,
            TuiAction::ApplySetup {
                preset_id: "minimal".into(),
            }
        );
    }

    #[test]
    fn tweaks_modal_supports_single_and_multi_select() {
        let mut app = AppState::new(sample_platform());
        app.select_tab(TabKind::Tweaks);
        app.apply_load(TabLoadResult {
            tab: TabKind::Tweaks,
            report: Ok(sample_report(
                "tweaks",
                vec![
                    DiagnosticItem {
                        id: "dock-autohide".into(),
                        label: "[ui] Auto-Hide the Dock".into(),
                        status: CheckStatus::Warn,
                        message: "unset -> target=true".into(),
                        remediation: None,
                    },
                    DiagnosticItem {
                        id: "finder-show-path-bar".into(),
                        label: "[developer] Show Finder Path Bar".into(),
                        status: CheckStatus::Warn,
                        message: "unset -> target=true".into(),
                        remediation: None,
                    },
                ],
            )),
        });

        app.open_action_modal();
        assert_eq!(
            app.modal.as_ref().expect("modal").action,
            TuiAction::ApplyTweaks {
                only: Some("dock-autohide".into()),
            }
        );
        app.modal = None;

        app.active_state_mut().toggle_selected();
        app.active_state_mut().select_next();
        app.active_state_mut().toggle_selected();
        app.open_action_modal();
        assert_eq!(
            app.modal.as_ref().expect("modal").action,
            TuiAction::ApplyTweaks {
                only: Some("dock-autohide,finder-show-path-bar".into()),
            }
        );
    }

    #[test]
    fn clean_modal_targets_selected_safe_rules_and_excludes_total_row() {
        let mut app = AppState::new(sample_platform());
        app.select_tab(TabKind::Clean);
        app.apply_load(TabLoadResult {
            tab: TabKind::Clean,
            report: Ok(sample_report(
                "clean",
                vec![
                    DiagnosticItem {
                        id: "npm-cache".into(),
                        label: "npm HTTP & Tarball Cache".into(),
                        status: CheckStatus::Warn,
                        message: "Zero risk — 220.4 MiB".into(),
                        remediation: None,
                    },
                    DiagnosticItem {
                        id: "clean-total".into(),
                        label: "Total Reclaimable".into(),
                        status: CheckStatus::Warn,
                        message: "220.4 MiB".into(),
                        remediation: None,
                    },
                ],
            )),
        });

        app.active_state_mut().toggle_selected();
        app.open_action_modal();
        assert_eq!(
            app.modal.as_ref().expect("clean modal").action,
            TuiAction::ApplyCleanSafe {
                rule_ids: vec!["npm-cache".into()],
            }
        );
    }
}
