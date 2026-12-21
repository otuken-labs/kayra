use gpui_kit::{
    Div, FontWeight, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div, px,
    rgb, rgba,
};
use otuken_core::model::{CheckStatus, RiskLevel};

// Deep Obsidian & Warm Amber palette (Zed / Linear / Raycast inspired)
pub const BG_CANVAS: u32 = 0x000b_0e14;
pub const BG_SIDEBAR: u32 = 0x0010_141d;
pub const BG_CARD: u32 = 0x0014_1924;
pub const BG_SURFACE: u32 = 0x001a_2030;
pub const BG_ROW_HOVER: u32 = 0x001c_2333;
pub const BG_ROW_SELECTED: u32 = 0x0021_2a3e;
pub const BORDER_SUBTLE: u32 = 0x0022_293a;
pub const BORDER_STRONG: u32 = 0x0031_3c54;

pub const TEXT_PRIMARY: u32 = 0x00f1_f5f9;
pub const TEXT_SECONDARY: u32 = 0x00cb_d5e1;
pub const TEXT_MUTED: u32 = 0x008b_9bb4;
pub const TEXT_DIM: u32 = 0x005b_6b85;

pub const ACCENT_AMBER: u32 = 0x00f5_9e0b;
pub const ACCENT_AMBER_HOVER: u32 = 0x00fb_bf24;
pub const ACCENT_CYAN: u32 = 0x0038_bdf8;

pub const STATUS_OK: u32 = 0x0022_c55e;
pub const STATUS_WARN: u32 = 0x00f5_9e0b;
pub const STATUS_ERR: u32 = 0x00ef_4444;
pub const STATUS_SKIP: u32 = 0x0064_748b;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Secondary,
    Ghost,
}

pub const fn status_color(status: CheckStatus) -> u32 {
    match status {
        CheckStatus::Ok => STATUS_OK,
        CheckStatus::Warn => STATUS_WARN,
        CheckStatus::Skipped => STATUS_SKIP,
        CheckStatus::Error => STATUS_ERR,
    }
}

pub const fn status_tint(status: CheckStatus) -> u32 {
    match status {
        CheckStatus::Ok => 0x22c5_5e24,
        CheckStatus::Warn => 0xf59e_0b26,
        CheckStatus::Skipped => 0x6474_8b24,
        CheckStatus::Error => 0xef44_4428,
    }
}

pub const fn color_tint(color: u32) -> u32 {
    (color << 8) | 0x22
}

pub const fn status_glyph(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Ok => "✓",
        CheckStatus::Warn => "!",
        CheckStatus::Skipped => "–",
        CheckStatus::Error => "✗",
    }
}

pub const fn status_label(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Ok => "OK",
        CheckStatus::Warn => "Actionable",
        CheckStatus::Skipped => "Skipped",
        CheckStatus::Error => "Error",
    }
}

pub const fn risk_color(risk: RiskLevel) -> u32 {
    match risk {
        RiskLevel::Zero => STATUS_OK,
        RiskLevel::Low => ACCENT_CYAN,
        RiskLevel::Medium => STATUS_WARN,
        RiskLevel::High => STATUS_ERR,
    }
}

pub const fn risk_label(risk: RiskLevel) -> &'static str {
    match risk {
        RiskLevel::Zero => "Zero",
        RiskLevel::Low => "Low",
        RiskLevel::Medium => "Medium",
        RiskLevel::High => "High",
    }
}

/// Dark-native interactive button matching Kayra's obsidian/amber visual system.
pub fn ui_button(
    id: impl Into<SharedString>,
    label: impl Into<String>,
    kind: BtnKind,
    compact: bool,
    disabled: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .px(if compact { px(10.) } else { px(14.) })
        .py(if compact { px(5.) } else { px(7.) })
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD);

    if disabled {
        return base
            .bg(rgb(BG_SURFACE))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .text_color(rgb(TEXT_DIM))
            .child(label.into());
    }

    match kind {
        BtnKind::Primary => base
            .cursor_pointer()
            .bg(rgb(ACCENT_AMBER))
            .border_1()
            .border_color(rgb(ACCENT_AMBER))
            .text_color(rgb(BG_CANVAS))
            .hover(|s| s.bg(rgb(ACCENT_AMBER_HOVER)))
            .child(label.into()),
        BtnKind::Secondary => base
            .cursor_pointer()
            .bg(rgb(BG_SURFACE))
            .border_1()
            .border_color(rgb(BORDER_STRONG))
            .text_color(rgb(TEXT_PRIMARY))
            .hover(|s| s.bg(rgb(BG_ROW_SELECTED)).border_color(rgb(ACCENT_CYAN)))
            .child(label.into()),
        BtnKind::Ghost => base
            .cursor_pointer()
            .bg(rgba(0x0000_0000))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .text_color(rgb(TEXT_SECONDARY))
            .hover(|s| s.bg(rgb(BG_ROW_HOVER)).text_color(rgb(TEXT_PRIMARY)))
            .child(label.into()),
    }
}

pub fn kpi_pill(label: &str, count: usize, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py(px(3.))
        .rounded_full()
        .bg(rgba(color_tint(color)))
        .child(div().size(px(6.)).rounded_full().bg(rgb(color)))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(TEXT_SECONDARY))
                .child(format!("{label} {count}")),
        )
}

pub fn small_badge(text: impl Into<String>, color: u32) -> Div {
    div()
        .px_2()
        .py(px(2.))
        .rounded_full()
        .bg(rgba(color_tint(color)))
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child(text.into())
}

/// Format an ISO-8601 UTC timestamp (`2026-12-21T14:09:10Z`) into a compact label (`12-21 14:09`).
#[must_use]
pub fn compact_timestamp(raw: &str) -> String {
    if raw.len() >= 16 && raw.as_bytes().get(10) == Some(&b'T') {
        format!("{} {}", &raw[5..10], &raw[11..16])
    } else {
        raw.to_string()
    }
}
