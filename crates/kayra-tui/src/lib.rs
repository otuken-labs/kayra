//! Interactive 5-tab TUI for Kayra (`Setup | Update | Clean | Doctor | Backup`).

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
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::{Frame, Terminal};

const TAB_TITLES: [&str; 5] = [
    "1: Setup",
    "2: Update",
    "3: Clean (Alaz)",
    "4: Doctor",
    "5: Backup",
];

/// Identifier for each of the 5 Kayra TUI modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabKind {
    Setup = 0,
    Update = 1,
    Clean = 2,
    Doctor = 3,
    Backup = 4,
}

impl TabKind {
    pub const ALL: [Self; 5] = [
        Self::Setup,
        Self::Update,
        Self::Clean,
        Self::Doctor,
        Self::Backup,
    ];

    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index % 5 {
            0 => Self::Setup,
            1 => Self::Update,
            2 => Self::Clean,
            3 => Self::Doctor,
            _ => Self::Backup,
        }
    }

    #[must_use]
    pub const fn supports_multi_select(self) -> bool {
        matches!(self, Self::Update)
    }
}

/// Interactive action triggered from the TUI after user confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    ApplySetup { preset_id: String },
    ApplyUpdate { sections: Vec<String> },
    RunCleanDryRun,
    RunDoctor,
    RunBackupDryRun,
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
        if let Some(item) = self.items.get(self.selected) {
            if !self.checked.remove(&item.id) {
                self.checked.insert(item.id.clone());
            }
        }
    }

    fn current_item(&self) -> Option<&DiagnosticItem> {
        self.items.get(self.selected)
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
    tabs: [TabState; 5],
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
        self.active_tab = TabKind::from_index(self.active_tab.index() + 4);
    }

    fn select_tab(&mut self, tab: TabKind) {
        self.active_tab = tab;
    }

    fn apply_load(&mut self, result: TabLoadResult) {
        let tab = result.tab;
        let ok = result.report.is_ok();
        self.tabs[tab.index()].apply_load_result(result.report);
        if ok {
            self.status_message = format!("Loaded {}", TAB_TITLES[tab.index()]);
        } else {
            self.status_message = format!("Failed to load {}", TAB_TITLES[tab.index()]);
        }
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
                let sections: Vec<String> = if !state.checked.is_empty() {
                    state.checked.iter().cloned().collect()
                } else if let Some(item) = state.current_item()
                    && item.status == CheckStatus::Warn
                {
                    vec![item.id.clone()]
                } else {
                    state
                        .items
                        .iter()
                        .filter(|i| i.status == CheckStatus::Warn)
                        .map(|i| i.id.clone())
                        .collect()
                };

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
            TabKind::Clean => ConfirmModal {
                title: " Confirm Clean Preview ".into(),
                message: "Run `kayra clean --profile safe --dry-run` in terminal output?".into(),
                action: TuiAction::RunCleanDryRun,
            },
            TabKind::Doctor => ConfirmModal {
                title: " Confirm Doctor Check ".into(),
                message: "Run `kayra doctor` diagnostic summary in terminal output?".into(),
                action: TuiAction::RunDoctor,
            },
            TabKind::Backup => ConfirmModal {
                title: " Confirm Backup Preview ".into(),
                message: "Run `kayra backup --dry-run` preview in terminal output?".into(),
                action: TuiAction::RunBackupDryRun,
            },
        };

        self.modal = Some(modal);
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

fn status_badge(status: CheckStatus) -> (&'static str, Color) {
    match status {
        CheckStatus::Ok => ("✓", Color::Green),
        CheckStatus::Warn => ("!", Color::Yellow),
        CheckStatus::Error => ("✗", Color::Red),
        CheckStatus::Skipped => ("•", Color::DarkGray),
    }
}

fn draw_ui(frame: &mut Frame, state: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let titles: Vec<Line> = TAB_TITLES
        .iter()
        .map(|t| Line::from(Span::styled(*t, Style::default().fg(Color::Cyan))))
        .collect();

    let header = Tabs::new(titles)
        .block(Block::default().borders(Borders::ALL).title(format!(
            " Kayra — Otuken Developer Toolbox ({} / {}) ",
            state.platform.os.as_str(),
            state.platform.arch
        )))
        .select(state.active_tab.index())
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );

    frame.render_widget(header, chunks[0]);
    draw_body(frame, state, chunks[1]);

    let help = if state.active_tab.supports_multi_select() {
        format!(
            "[1-5/Tab] tabs | [↑↓/jk] move | [Space] toggle | [Enter] apply | [r] refresh | [q] quit  •  {}",
            state.status_message
        )
    } else {
        format!(
            "[1-5/Tab] tabs | [↑↓/jk] move | [Enter] action | [r] refresh | [q] quit  •  {}",
            state.status_message
        )
    };
    let footer = Paragraph::new(help)
        .style(Style::default().fg(Color::DarkGray))
        .block(Block::default().borders(Borders::ALL));
    frame.render_widget(footer, chunks[2]);

    if let Some(modal) = &state.modal {
        let area = centered_rect(70, 40, frame.area());
        frame.render_widget(Clear, area);
        let text = format!(
            "{}\n\n[y / Enter] Confirm    [n / Esc] Cancel",
            modal.message
        );
        let popup = Paragraph::new(text)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::Yellow))
                    .title(modal.title.as_str()),
            )
            .wrap(Wrap { trim: true });
        frame.render_widget(popup, area);
    }
}

fn draw_body(frame: &mut Frame, state: &AppState, area: Rect) {
    let tab_state = state.active_state();
    let title = format!(" {} ", TAB_TITLES[state.active_tab.index()]);

    if tab_state.loading && tab_state.items.is_empty() {
        let loading = Paragraph::new("Loading live module data...")
            .style(Style::default().fg(Color::Cyan))
            .block(Block::default().borders(Borders::ALL).title(title))
            .wrap(Wrap { trim: true });
        frame.render_widget(loading, area);
        return;
    }

    if let Some(err) = &tab_state.error {
        let err_widget = Paragraph::new(format!(
            "Error loading module: {err}\n\nPress [r] to retry."
        ))
        .style(Style::default().fg(Color::Red))
        .block(Block::default().borders(Borders::ALL).title(title))
        .wrap(Wrap { trim: true });
        frame.render_widget(err_widget, area);
        return;
    }

    let multi = state.active_tab.supports_multi_select();
    let list_items: Vec<ListItem> = tab_state
        .items
        .iter()
        .map(|item| {
            let (icon, color) = status_badge(item.status);
            let checkbox = if multi {
                if tab_state.checked.contains(&item.id) {
                    "[x] "
                } else {
                    "[ ] "
                }
            } else {
                ""
            };
            let line = Line::from(vec![
                Span::styled(checkbox, Style::default().fg(Color::Cyan)),
                Span::styled(format!("{icon} "), Style::default().fg(color)),
                Span::styled(format!("[{}] ", item.id), Style::default().fg(Color::Gray)),
                Span::styled(
                    format!("{}: ", item.label),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(item.message.clone()),
            ]);
            ListItem::new(line)
        })
        .collect();

    let mut list_state = ListState::default();
    if !tab_state.items.is_empty() {
        list_state.select(Some(tab_state.selected));
    }

    let block_title = if tab_state.loading {
        format!(" {} (refreshing...) ", TAB_TITLES[state.active_tab.index()])
    } else {
        title
    };

    let list = List::new(list_items)
        .block(Block::default().borders(Borders::ALL).title(block_title))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");

    frame.render_stateful_widget(list, area, &mut list_state);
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
        assert_eq!(app.active_tab, TabKind::Backup);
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
}
