//! Interactive 5-tab TUI for Kayra (`Setup | Update | Clean | Doctor | Backup`).

use std::io;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use otuken_core::model::PlatformInfo;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Tabs, Wrap};
use ratatui::{Frame, Terminal};

const TAB_TITLES: [&str; 5] = [
    "1: Setup",
    "2: Update",
    "3: Clean (Alaz)",
    "4: Doctor",
    "5: Backup",
];

struct AppState {
    platform: PlatformInfo,
    active_tab: usize,
    should_quit: bool,
}

impl AppState {
    const fn new(platform: PlatformInfo) -> Self {
        Self {
            platform,
            active_tab: 0,
            should_quit: false,
        }
    }

    fn next_tab(&mut self) {
        self.active_tab = (self.active_tab + 1) % TAB_TITLES.len();
    }

    fn prev_tab(&mut self) {
        self.active_tab = (self.active_tab + TAB_TITLES.len() - 1) % TAB_TITLES.len();
    }
}

/// Launch the interactive Kayra TUI.
pub fn run(platform: PlatformInfo) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let mut state = AppState::new(platform);

    let result = event_loop(&mut terminal, &mut state);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
) -> Result<()> {
    while !state.should_quit {
        terminal.draw(|frame| draw_ui(frame, state))?;

        if event::poll(Duration::from_millis(120))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => state.should_quit = true,
                KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => state.next_tab(),
                KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => state.prev_tab(),
                KeyCode::Char('1') => state.active_tab = 0,
                KeyCode::Char('2') => state.active_tab = 1,
                KeyCode::Char('3') => state.active_tab = 2,
                KeyCode::Char('4') => state.active_tab = 3,
                KeyCode::Char('5') => state.active_tab = 4,
                _ => {}
            }
        }
    }
    Ok(())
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
        .select(state.active_tab)
        .highlight_style(
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        );

    frame.render_widget(header, chunks[0]);

    let body_text = match state.active_tab {
        0 => {
            "Setup Module — Declarative developer presets (Minimal, Web, Mobile, Systems).\n\nCLI: kayra setup --list | kayra setup --preset minimal --dry-run"
        }
        1 => {
            "Update Module — Parallel updater across Homebrew, mise, npm, pnpm, CocoaPods, VS Code, and Agent Skills.\n\nCLI: kayra update --check | kayra update --apply"
        }
        2 => {
            "Clean Module (Alaz Engine) — Rule-driven, hard-whitelisted developer cache scanner & cleaner.\n\nCLI: kayra clean --profile safe --dry-run"
        }
        3 => {
            "Doctor Module — Environment health diagnostics (shims, System Java, Starship cache, Podman virtiofs).\n\nCLI: kayra doctor | kayra doctor --json"
        }
        _ => {
            "Backup Module — Dry-run-first dotfiles & toolchain inventory snapshot with SHA-256 verification.\n\nCLI: kayra backup --dry-run"
        }
    };

    let body = Paragraph::new(body_text)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(format!(" {} ", TAB_TITLES[state.active_tab])),
        )
        .wrap(Wrap { trim: true });

    frame.render_widget(body, chunks[1]);

    let footer =
        Paragraph::new("Navigation: [1-5] or [Tab / ← / →] switch modules  |  [q / Esc] quit")
            .style(Style::default().fg(Color::DarkGray))
            .block(Block::default().borders(Borders::ALL));

    frame.render_widget(footer, chunks[2]);
}
