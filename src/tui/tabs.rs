//! The stage tab bar, the sub-tab bar and the panel that holds a tab's content.
//!
//! EXPERIMENTAL (local mockup branch): besides the current look there are three alternative
//! treatments, chosen with `QSMXT_TAB_STYLE=a|b|c` (or a per-thread override in tests). Only the
//! rendering differs; keys and state are the same for every style.
//!
//! - `Current`: a bordered `Tabs` row, sub-tabs + hint as the panel's first two rows.
//! - `Filled` (A): a filled bar with an inverted active tab; the sub-tabs hang beneath it as a
//!   second strip, bracketed by their `[`/`]` keys.
//! - `Pills` (B): brand chip, quiet tab labels and an accent underline on a rule; sub-tabs are
//!   pills inside a dim rounded panel, with a key hint and an `n/m` counter.
//! - `Folder` (C): box-drawing folder tabs; the active tab's border opens into the panel, and
//!   the active sub-tab opens the same way into an inner rule.

use std::cell::Cell;
use std::sync::OnceLock;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Tabs},
    Frame,
};

use super::app::{App, TAB_NAMES};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStyle {
    Current,
    Filled,
    Pills,
    Folder,
}

impl TabStyle {
    #[cfg(test)]
    pub const ALL: [TabStyle; 4] = [TabStyle::Current, TabStyle::Filled, TabStyle::Pills, TabStyle::Folder];

    #[cfg(test)]
    pub fn slug(self) -> &'static str {
        match self {
            TabStyle::Current => "current",
            TabStyle::Filled => "a-filled",
            TabStyle::Pills => "b-pills",
            TabStyle::Folder => "c-folder",
        }
    }
}

thread_local! {
    static OVERRIDE: Cell<Option<TabStyle>> = const { Cell::new(None) };
}

/// The style in force: a test's override, else `QSMXT_TAB_STYLE`, else the current look.
pub fn style() -> TabStyle {
    if let Some(s) = OVERRIDE.with(|c| c.get()) {
        return s;
    }
    static ENV: OnceLock<TabStyle> = OnceLock::new();
    *ENV.get_or_init(|| match std::env::var("QSMXT_TAB_STYLE").unwrap_or_default().to_ascii_lowercase().as_str() {
        "a" | "filled" => TabStyle::Filled,
        "b" | "pills" => TabStyle::Pills,
        "c" | "folder" => TabStyle::Folder,
        _ => TabStyle::Current,
    })
}

#[cfg(test)]
pub fn set_style_override(s: Option<TabStyle>) {
    OVERRIDE.with(|c| c.set(s));
}

/// Short names, used for inactive tabs when the full names do not fit the width.
const SHORT: [&str; TAB_NAMES.len()] = ["Input", "Prep", "QSM", "Sep", "Outputs", "Exec", "Methods"];

// Palette (256-colour indices: supported by every terminal the TUI targets).
const TEXT: Color = Color::Indexed(250);
const MUTED: Color = Color::Indexed(244);
const FAINT: Color = Color::Indexed(240);
const BAR_BG: Color = Color::Indexed(236);
const BAND_BG: Color = Color::Indexed(238);
const PILL_BG: Color = Color::Indexed(237);

fn version() -> String {
    // Development builds describe QSM.rs by a full commit hash: keep the line short.
    let core = env!("QSM_CORE_DESCRIBE");
    let core = if core.chars().count() > 16 { format!("{}…", core.chars().take(15).collect::<String>()) } else { core.to_string() };
    format!("QSMxT {} · QSM.rs {core}", env!("CARGO_PKG_VERSION"))
}

fn w(s: &str) -> usize {
    s.chars().count()
}

/// Write `s` at (`x`, `y`), clipped to `area`; returns the column after it.
fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, s: &str, style: Style) -> u16 {
    if x >= area.right() || y >= area.bottom() {
        return x + w(s) as u16;
    }
    let max = (area.right() - x) as usize;
    buf.set_stringn(x, y, s, max, style);
    x + w(s) as u16
}

/// The main tabs' labels at the least compression that fits: full names, then short names for
/// the inactive tabs, then their digits alone. The active tab always keeps its full name.
fn fit_labels(active: usize, avail: usize, total: impl Fn(&[String]) -> usize) -> Vec<String> {
    let mut last = Vec::new();
    for level in 0..3 {
        last = (0..TAB_NAMES.len())
            .map(|i| match (i == active, level) {
                (true, _) | (_, 0) => format!("{} {}", i + 1, TAB_NAMES[i]),
                (_, 1) => format!("{} {}", i + 1, SHORT[i]),
                _ => format!("{}", i + 1),
            })
            .collect();
        if total(&last) <= avail {
            break;
        }
    }
    last
}

/// A contiguous run of items around `active` that fits `avail` columns, counting `gap` between
/// items and one column for each `‹`/`›` marker shown when items are cut off. Returns `lo..hi`.
fn window(widths: &[usize], gap: usize, active: usize, avail: usize) -> (usize, usize) {
    let n = widths.len();
    let total = |lo: usize, hi: usize| {
        widths[lo..hi].iter().sum::<usize>() + gap * (hi - lo).saturating_sub(1) + usize::from(lo > 0) + usize::from(hi < n)
    };
    if total(0, n) <= avail {
        return (0, n);
    }
    let (mut lo, mut hi) = (active, active + 1);
    loop {
        let mut grew = false;
        if hi < n && total(lo, hi + 1) <= avail {
            hi += 1;
            grew = true;
        }
        if lo > 0 && total(lo - 1, hi) <= avail {
            lo -= 1;
            grew = true;
        }
        if !grew {
            return (lo, hi);
        }
    }
}

/// The active tab's sub-tabs and the index of the active one, when it has more than one.
fn subtabs(app: &App) -> Option<(Vec<&'static str>, usize)> {
    let pages = app.pages(app.active_tab);
    if pages.len() < 2 {
        return None;
    }
    let cur = app.page();
    let active = pages.iter().position(|&p| Some(p) == cur).unwrap_or(0);
    Some((pages.iter().map(|p| p.label()).collect(), active))
}

// ─── Header (main tab bar) ───

pub fn header_height() -> u16 {
    match style() {
        TabStyle::Current => 3,
        _ => 2,
    }
}

pub fn draw_header(f: &mut Frame, app: &App, area: Rect) {
    match style() {
        TabStyle::Current => draw_header_current(f, app, area),
        TabStyle::Filled => draw_header_filled(f.buffer_mut(), app, area),
        TabStyle::Pills => draw_header_pills(f.buffer_mut(), app, area),
        TabStyle::Folder => draw_header_folder(f.buffer_mut(), app, area),
    }
}

fn draw_header_current(f: &mut Frame, app: &App, area: Rect) {
    let titles: Vec<Line> = TAB_NAMES
        .iter()
        .enumerate()
        .map(|(i, t)| Line::from(format!(" {}:{} ", i + 1, t)))
        .collect();
    let tabs = Tabs::new(titles)
        .block(Block::default().borders(Borders::ALL).title(format!(
            " QSMxT ({}) / QSM.rs ({}) ",
            env!("CARGO_PKG_VERSION"),
            env!("QSM_CORE_DESCRIBE")
        )))
        .select(app.active_tab)
        .highlight_style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))
        .divider("|");
    f.render_widget(tabs, area);
}

/// A: a filled bar, the active tab inverted (black on yellow); the sub-tabs hang beneath it.
fn draw_header_filled(buf: &mut Buffer, app: &App, area: Rect) {
    let width = area.width as usize;
    let active = app.active_tab;
    let (y0, y1) = (area.y, area.y + 1);
    buf.set_style(Rect { height: 1, ..area }, Style::default().bg(BAR_BG));

    let labels = fit_labels(active, width, |l| l.iter().map(|s| w(s) + 2).sum::<usize>() + l.len() - 1);
    let mut x = area.x;
    let mut anchor = area.x;
    for (i, l) in labels.iter().enumerate() {
        if i > 0 {
            x = put(buf, area, x, y0, "│", Style::default().fg(FAINT).bg(BAR_BG));
        }
        if i == active {
            anchor = x;
            let st = Style::default().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD);
            x = put(buf, area, x, y0, &format!(" {l} "), st);
        } else {
            let (digit, name) = l.split_at(1);
            x = put(buf, area, x, y0, " ", Style::default().bg(BAR_BG));
            x = put(buf, area, x, y0, digit, Style::default().fg(Color::Yellow).bg(BAR_BG));
            x = put(buf, area, x, y0, &format!("{name} "), Style::default().fg(TEXT).bg(BAR_BG));
        }
    }
    let ver = version();
    let mut ver_on_bar = false;
    if (x - area.x) as usize + w(&ver) + 2 <= width {
        put(buf, area, area.right() - w(&ver) as u16 - 1, y0, &ver, Style::default().fg(MUTED).bg(BAR_BG));
        ver_on_bar = true;
    }

    // Row 2: the sub-tab strip, starting under the active tab (pulled left if it would overflow).
    let mut strip_end = anchor;
    if let Some((names, cur)) = subtabs(app) {
        let items: Vec<String> = names.iter().map(|n| format!(" {n} ")).collect();
        let widths: Vec<usize> = items.iter().map(|s| w(s)).collect();
        let (lo, hi) = window(&widths, 0, cur, width.saturating_sub(4));
        let strip_w = 4 + widths[lo..hi].iter().sum::<usize>() + usize::from(lo > 0) + usize::from(hi < items.len());
        let start = (anchor as usize).min((area.right() as usize).saturating_sub(strip_w)) as u16;
        let band = Style::default().bg(BAND_BG);
        let key = band.fg(Color::Yellow).add_modifier(Modifier::BOLD);
        let mut x = put(buf, area, start, y1, " ", band);
        x = put(buf, area, x, y1, "[", key);
        if lo > 0 {
            x = put(buf, area, x, y1, "‹", band.fg(MUTED));
        }
        for (i, item) in items.iter().enumerate().take(hi).skip(lo) {
            let st = if i == cur {
                Style::default().fg(Color::Black).bg(Color::Indexed(222)).add_modifier(Modifier::BOLD)
            } else {
                band.fg(TEXT)
            };
            x = put(buf, area, x, y1, item, st);
        }
        if hi < items.len() {
            x = put(buf, area, x, y1, "›", band.fg(MUTED));
        }
        x = put(buf, area, x, y1, "]", key);
        strip_end = put(buf, area, x, y1, " ", band);
    }
    if !ver_on_bar && (strip_end as usize) + w(&ver) + 2 <= area.right() as usize {
        put(buf, area, area.right() - w(&ver) as u16 - 1, y1, &ver, Style::default().fg(MUTED));
    }
}

/// B: a brand chip and quiet labels; the active one bold, underlined by an accent bar on a rule.
fn draw_header_pills(buf: &mut Buffer, app: &App, area: Rect) {
    let width = area.width as usize;
    let active = app.active_tab;
    let (y0, y1) = (area.y, area.y + 1);
    let brand = " QSMxT ";
    let lead = 1 + w(brand) + 2;
    // Three columns between labels, two when that keeps the inactive tabs' (short) names.
    let total = |gap: usize| move |l: &[String]| lead + l.iter().map(|s| w(s)).sum::<usize>() + gap * (l.len() - 1) + 1;
    let mut gap = 3;
    let mut labels = fit_labels(active, width, total(3));
    if labels.iter().any(|l| w(l) == 1) {
        gap = 2;
        labels = fit_labels(active, width, total(2));
    }

    put(buf, area, area.x, y1, &"─".repeat(width), Style::default().fg(FAINT));
    let mut x = put(buf, area, area.x + 1, y0, brand, Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD));
    x += 2;
    let mut underline = (0u16, 0u16);
    for (i, l) in labels.iter().enumerate() {
        if i > 0 {
            x += gap;
        }
        let (digit, name) = l.split_at(1);
        if i == active {
            underline = (x.saturating_sub(1), x + w(l) as u16 + 1);
            x = put(buf, area, x, y0, digit, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));
            x = put(buf, area, x, y0, name, Style::default().fg(Color::White).add_modifier(Modifier::BOLD));
        } else {
            x = put(buf, area, x, y0, digit, Style::default().fg(MUTED));
            x = put(buf, area, x, y0, name, Style::default().fg(TEXT));
        }
    }
    let (ux0, ux1) = underline;
    put(buf, area, ux0, y1, &"━".repeat((ux1 - ux0) as usize), Style::default().fg(Color::Cyan));

    // The version sits in the rule, right-aligned, unless it would cross the underline.
    let ver = format!(" {} ", version());
    let vx = area.right().saturating_sub(w(&ver) as u16 + 2);
    if vx > ux1 + 1 && vx > area.x {
        put(buf, area, vx, y1, &ver, Style::default().fg(MUTED));
    }
}

/// The columns of the folder-tab layout: for each tab its left and right border columns.
fn folder_layout(active: usize, area: Rect) -> (Vec<String>, Vec<(u16, u16)>) {
    let labels = fit_labels(active, area.width as usize, |l| 1 + l.iter().map(|s| w(s) + 3).sum::<usize>());
    let mut x = area.x;
    let mut cols = Vec::new();
    for l in &labels {
        let right = x + w(l) as u16 + 3;
        cols.push((x, right));
        x = right;
    }
    (labels, cols)
}

/// C: folder tabs. The active tab has a rounded top; its sides run down into the panel border,
/// which is opened beneath it by [`after_form`].
fn draw_header_folder(buf: &mut Buffer, app: &App, area: Rect) {
    let active = app.active_tab;
    let (y0, y1) = (area.y, area.y + 1);
    let (labels, cols) = folder_layout(active, area);
    let frame = Style::default();
    for (i, (l, &(lx, rx))) in labels.iter().zip(&cols).enumerate() {
        let (digit, name) = l.split_at(1);
        let x = put(buf, area, lx + 2, y1, digit, if i == active {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(MUTED)
        });
        put(buf, area, x, y1, name, if i == active {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(TEXT)
        });
        if i == active {
            put(buf, area, lx, y0, "╭", frame);
            put(buf, area, lx + 1, y0, &"─".repeat((rx - lx - 1) as usize), frame);
            put(buf, area, rx, y0, "╮", frame);
            put(buf, area, lx, y1, "│", frame);
            put(buf, area, rx, y1, "│", frame);
        } else if i + 1 != active && i + 1 < labels.len() {
            put(buf, area, rx, y1, "·", Style::default().fg(FAINT));
        }
    }
    // The version on the top row, right-aligned, or left of the active tab if that is where it fits.
    let ver = version();
    let (alx, arx) = cols[active];
    let vx = area.right().saturating_sub(w(&ver) as u16 + 1);
    if vx > arx + 1 {
        put(buf, area, vx, y0, &ver, Style::default().fg(MUTED));
    } else if area.x + 1 + w(&ver) as u16 + 1 < alx {
        put(buf, area, area.x + 1, y0, &ver, Style::default().fg(MUTED));
    }
}

/// Drawn after the form: the folder style opens the panel's top border under the active tab.
pub fn after_form(f: &mut Frame, app: &App, header: Rect, form: Rect) {
    if style() != TabStyle::Folder {
        return;
    }
    let (_, cols) = folder_layout(app.active_tab, header);
    let (lx, rx) = cols[app.active_tab];
    let buf = f.buffer_mut();
    let y = form.y;
    let frame = Style::default();
    // At the panel's edge the tab's side simply continues as the panel's side.
    put(buf, form, lx, y, if lx == form.x { "│" } else { "╯" }, frame);
    put(buf, form, lx + 1, y, &" ".repeat((rx - lx - 1) as usize), frame);
    if rx + 1 >= form.right() {
        put(buf, form, rx, y, "│", frame);
    } else {
        put(buf, form, rx, y, "╰", frame);
    }
}

// ─── Panel ───

/// The bordered panel a tab's content sits in.
pub fn panel(app: &App) -> Block<'static> {
    let tab = TAB_NAMES[app.active_tab];
    let sub = subtabs(app).map(|(names, cur)| names[cur]);
    match style() {
        TabStyle::Current => Block::default().borders(Borders::ALL).title(format!(" {tab} ")),
        TabStyle::Filled => {
            let mut spans = vec![Span::raw(" "), Span::styled(tab, Style::default().add_modifier(Modifier::BOLD))];
            if let Some(s) = sub {
                spans.push(Span::styled(" › ", Style::default().fg(MUTED)));
                spans.push(Span::styled(s, Style::default().fg(Color::Yellow)));
            }
            spans.push(Span::raw(" "));
            Block::default().borders(Borders::ALL).title(Line::from(spans))
        }
        TabStyle::Pills => {
            let mut spans = vec![Span::raw(" "), Span::styled(tab, Style::default().fg(TEXT))];
            if let Some(s) = sub {
                spans.push(Span::styled(" › ", Style::default().fg(MUTED)));
                spans.push(Span::styled(s, Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
            }
            spans.push(Span::raw(" "));
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(FAINT))
                .title(Line::from(spans))
        }
        TabStyle::Folder => Block::default().borders(Borders::ALL).border_type(BorderType::Rounded),
    }
}

// ─── Sub-tabs (inside the panel) ───

/// Rows the sub-tab bar takes at the top of the panel (0 when the tab has one page).
pub fn subtab_rows(app: &App) -> u16 {
    match (style(), subtabs(app)) {
        (_, None) | (TabStyle::Filled, _) => 0,
        _ => 2,
    }
}

pub fn draw_subtabs(f: &mut Frame, app: &App, area: Rect) {
    let Some((names, cur)) = subtabs(app) else { return };
    match style() {
        TabStyle::Current => draw_subtabs_current(f, &names, cur, area),
        TabStyle::Filled => {}
        TabStyle::Pills => draw_subtabs_pills(f.buffer_mut(), &names, cur, area),
        TabStyle::Folder => draw_subtabs_folder(f.buffer_mut(), &names, cur, area),
    }
}

fn draw_subtabs_current(f: &mut Frame, names: &[&str], cur: usize, area: Rect) {
    let titles: Vec<Line> = names.iter().map(|n| Line::from(format!(" {n} "))).collect();
    let sub = Tabs::new(titles)
        .select(cur)
        .highlight_style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD | Modifier::UNDERLINED))
        .divider("|");
    let hint = Paragraph::new(Line::from(Span::styled(" [ ] switch sub-tabs", Style::default().fg(Color::DarkGray))));
    f.render_widget(sub, Rect { height: 1, ..area });
    f.render_widget(hint, Rect { y: area.y + 1, height: 1, ..area });
}

/// B: pills, the active one filled with the accent; a key hint and counter on the right.
fn draw_subtabs_pills(buf: &mut Buffer, names: &[&str], cur: usize, area: Rect) {
    let width = area.width as usize;
    let items: Vec<String> = names.iter().map(|n| format!(" {n} ")).collect();
    let widths: Vec<usize> = items.iter().map(|s| w(s)).collect();
    let counter = format!("{}/{}", cur + 1, names.len());
    let hint_w = w("[ ] sub-tab  ") + w(&counter) + 1;
    let all = widths.iter().sum::<usize>() + widths.len() - 1 + 1;
    let show_hint = all + hint_w + 2 <= width;
    let avail = if show_hint { width - hint_w - 2 } else { width.saturating_sub(1) };
    let (lo, hi) = window(&widths, 1, cur, avail);

    let y = area.y;
    let mut x = area.x + 1;
    if lo > 0 {
        x = put(buf, area, x, y, "‹", Style::default().fg(MUTED));
    }
    for (i, item) in items.iter().enumerate().take(hi).skip(lo) {
        if i > lo {
            x += 1;
        }
        let st = if i == cur {
            Style::default().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(TEXT).bg(PILL_BG)
        };
        x = put(buf, area, x, y, item, st);
    }
    if hi < items.len() {
        put(buf, area, x, y, "›", Style::default().fg(MUTED));
    }
    if show_hint {
        let key = Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD);
        let dim = Style::default().fg(MUTED);
        let mut x = area.right() - hint_w as u16;
        x = put(buf, area, x, y, "[", key);
        x = put(buf, area, x, y, " ", dim);
        x = put(buf, area, x, y, "]", key);
        x = put(buf, area, x, y, " sub-tab  ", dim);
        put(buf, area, x, y, &counter, Style::default().fg(TEXT));
    }
}

/// C: the sub-tabs over a rule; the active one framed, its frame opening into the rule.
fn draw_subtabs_folder(buf: &mut Buffer, names: &[&str], cur: usize, area: Rect) {
    let width = area.width as usize;
    let (y0, y1) = (area.y, area.y + 1);
    let frame = Style::default().fg(MUTED);
    let widths: Vec<usize> = names.iter().map(|n| w(n) + 3).collect(); // " name " + one border column
    let hint = "[ ]";
    let all = 2 + widths.iter().sum::<usize>();
    let show_hint = all + w(hint) + 2 <= width;
    let avail = if show_hint { width - w(hint) - 3 } else { width.saturating_sub(2) };
    let (lo, hi) = window(&widths, 0, cur, avail);

    put(buf, area, area.x, y1, &"─".repeat(width), frame);
    // Join the rule to the panel's sides.
    if area.x > 0 {
        buf.set_string(area.x - 1, y1, "├", Style::default());
    }
    if area.right() < buf.area.right() {
        buf.set_string(area.right(), y1, "┤", Style::default());
    }
    let mut x = area.x + 1;
    if lo > 0 {
        x = put(buf, area, x, y0, "‹", Style::default().fg(MUTED));
    }
    for i in lo..hi {
        let (lx, rx) = (x, x + w(names[i]) as u16 + 3);
        if i == cur {
            put(buf, area, lx, y0, "╭", frame);
            put(buf, area, lx + 1, y0, "─", frame);
            put(buf, area, lx + 2, y0, names[i], Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD));
            put(buf, area, rx - 1, y0, "─", frame);
            put(buf, area, rx, y0, "╮", frame);
            put(buf, area, lx, y1, "╯", frame);
            put(buf, area, lx + 1, y1, &" ".repeat((rx - lx - 1) as usize), frame);
            put(buf, area, rx, y1, "╰", frame);
        } else {
            put(buf, area, lx + 2, y0, names[i], Style::default().fg(TEXT));
        }
        x = rx;
    }
    if hi < names.len() {
        put(buf, area, x + 1, y0, "›", Style::default().fg(MUTED));
    }
    if show_hint {
        let x = area.right() - w(hint) as u16 - 1;
        put(buf, area, x, y0, hint, Style::default().fg(Color::DarkGray));
    }
}
