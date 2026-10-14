//! Mockup snapshots of the tab-bar styles in [`super::tabs`]: real app state rendered through
//! each style with `TestBackend`, written as .txt, .ans (ANSI) and one colour HTML page.
//!
//! Run: `QSMXT_MOCKUP_DIR=/path cargo test --bin qsmxt tab_mockups -- --ignored`

use std::fmt::Write as _;

use ratatui::{
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
    Terminal,
};

use super::app::{App, Page, TAB_OUTPUTS, TAB_PREPROCESSING, TAB_QSM};
use super::tabs::{set_style_override, TabStyle};

struct Scenario {
    slug: &'static str,
    title: &'static str,
    setup: fn(&mut App),
}

fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario { slug: "tab1-input", title: "1 Input (no sub-tabs)", setup: |_| {} },
        Scenario {
            slug: "tab2-masking",
            title: "2 Preprocessing › Masking",
            setup: |a| {
                a.active_tab = TAB_PREPROCESSING;
                a.sub_page[TAB_PREPROCESSING] = Some(Page::Masking);
            },
        },
        Scenario {
            slug: "tab3-inversion",
            title: "3 QSM › Inversion",
            setup: |a| {
                a.active_tab = TAB_QSM;
                a.sub_page[TAB_QSM] = Some(Page::Inversion);
            },
        },
        Scenario {
            slug: "tab3-inversion-multiorient",
            title: "3 QSM › Inversion, with multi-orientation on (five sub-tabs)",
            setup: |a| {
                a.filter_state.orientation_group = "acq".into();
                a.active_tab = TAB_QSM;
                a.sub_page[TAB_QSM] = Some(Page::Inversion);
            },
        },
        Scenario {
            slug: "tab5-segmentation",
            title: "5 Other outputs › Segmentation",
            setup: |a| {
                a.active_tab = TAB_OUTPUTS;
                a.sub_page[TAB_OUTPUTS] = Some(Page::Segmentation);
            },
        },
    ]
}

const SIZES: [(u16, u16); 2] = [(120, 40), (80, 24)];

fn describe(style: TabStyle) -> (&'static str, &'static str) {
    match style {
        TabStyle::Current => ("Current", "Today's look: a bordered ratatui Tabs row with the versions in its title, yellow bold active tab, '|' dividers. Sub-tabs are a second Tabs row inside the panel (yellow, bold, underlined) with a '[ ] switch sub-tabs' hint row."),
        TabStyle::Filled => ("A · Filled bar", "A filled bar (256-colour grey 236) with the active tab inverted black on yellow and dim '│' separators; inactive digits in yellow as key hints. The sub-tabs hang beneath the active tab as a lighter strip bracketed by their own keys '[' … ']', the active one on pale yellow. The panel title becomes a breadcrumb (Preprocessing › Masking). Saves three rows."),
        TabStyle::Pills => ("B · Pills and underline", "A cyan brand chip, quiet labels and a cyan '━' underline on a dim rule under the active tab; the versions sit in the rule. Sub-tabs are pills inside a dim rounded panel: active filled cyan, inactive on dark grey, with a '[ ] sub-tab  2/5' hint and counter on the right."),
        TabStyle::Folder => ("C · Folder tabs", "Box-drawing folder tabs: the active tab has a rounded top and its sides run into the rounded panel, whose border opens beneath it. Sub-tabs repeat the idea one level down: the active one is framed and opens into an inner rule. No panel title (the tab is the title)."),
    }
}

fn render(app: &mut App, style: TabStyle, w: u16, h: u16) -> Buffer {
    set_style_override(Some(style));
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| super::ui::draw(f, app)).unwrap();
    set_style_override(None);
    terminal.backend().buffer().clone()
}

fn to_text(buf: &Buffer) -> String {
    let mut s = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            s.push_str(buf[(x, y)].symbol());
        }
        s.push('\n');
    }
    s
}

const NAMED: [(u8, u8, u8); 16] = [
    (0x00, 0x00, 0x00), (0xcd, 0x31, 0x31), (0x0d, 0xbc, 0x79), (0xe5, 0xe5, 0x10),
    (0x24, 0x72, 0xc8), (0xbc, 0x3f, 0xbc), (0x11, 0xa8, 0xcd), (0xe5, 0xe5, 0xe5),
    (0x66, 0x66, 0x66), (0xf1, 0x4c, 0x4c), (0x23, 0xd1, 0x8b), (0xf5, 0xf5, 0x43),
    (0x3b, 0x8e, 0xea), (0xd6, 0x70, 0xd6), (0x29, 0xb8, 0xdb), (0xff, 0xff, 0xff),
];

fn named_index(c: Color) -> Option<u8> {
    Some(match c {
        Color::Black => 0, Color::Red => 1, Color::Green => 2, Color::Yellow => 3,
        Color::Blue => 4, Color::Magenta => 5, Color::Cyan => 6, Color::Gray => 7,
        Color::DarkGray => 8, Color::LightRed => 9, Color::LightGreen => 10, Color::LightYellow => 11,
        Color::LightBlue => 12, Color::LightMagenta => 13, Color::LightCyan => 14, Color::White => 15,
        _ => return None,
    })
}

/// A colour as RGB (xterm palette); `None` for the terminal default.
fn rgb(c: Color) -> Option<(u8, u8, u8)> {
    if let Some(i) = named_index(c) {
        return Some(NAMED[i as usize]);
    }
    match c {
        Color::Indexed(i) if i < 16 => Some(NAMED[i as usize]),
        Color::Indexed(i) if i < 232 => {
            let lv = [0u8, 95, 135, 175, 215, 255];
            let i = i - 16;
            Some((lv[(i / 36) as usize], lv[((i / 6) % 6) as usize], lv[(i % 6) as usize]))
        }
        Color::Indexed(i) => {
            let g = 8 + 10 * (i - 232);
            Some((g, g, g))
        }
        Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    }
}

const DEFAULT_FG: (u8, u8, u8) = (0xd4, 0xd4, 0xd4);
const DEFAULT_BG: (u8, u8, u8) = (0x16, 0x18, 0x1c);

fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The buffer as a `<pre>` of styled runs.
fn to_html(buf: &Buffer) -> String {
    let mut out = String::from("<pre class=\"term\">");
    for y in 0..buf.area.height {
        let mut run_style = String::new();
        let mut run = String::new();
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            let m = cell.modifier;
            let (mut fg, mut bg) = (rgb(cell.fg).unwrap_or(DEFAULT_FG), rgb(cell.bg));
            if m.contains(Modifier::REVERSED) {
                let f = fg;
                fg = bg.unwrap_or(DEFAULT_BG);
                bg = Some(f);
            }
            let mut st = format!("color:{}", hex(fg));
            if let Some(b) = bg {
                let _ = write!(st, ";background:{}", hex(b));
            }
            if m.contains(Modifier::BOLD) {
                st.push_str(";font-weight:700");
            }
            if m.contains(Modifier::DIM) {
                st.push_str(";opacity:.6");
            }
            if m.contains(Modifier::ITALIC) {
                st.push_str(";font-style:italic");
            }
            if m.contains(Modifier::UNDERLINED) {
                st.push_str(";text-decoration:underline");
            }
            if st != run_style && !run.is_empty() {
                let _ = write!(out, "<span style=\"{run_style}\">{}</span>", esc(&run));
                run.clear();
            }
            run_style = st;
            run.push_str(cell.symbol());
        }
        let _ = write!(out, "<span style=\"{run_style}\">{}</span>\n", esc(&run));
    }
    out.push_str("</pre>");
    out
}

fn sgr_color(c: Color, bg: bool) -> String {
    let base = if bg { 40 } else { 30 };
    match (c, named_index(c)) {
        (_, Some(i)) if i < 8 => format!("{}", base + i as u16),
        (_, Some(i)) => format!("{}", base + 60 + (i as u16 - 8)),
        (Color::Indexed(i), _) => format!("{};5;{i}", base + 8),
        (Color::Rgb(r, g, b), _) => format!("{};2;{r};{g};{b}", base + 8),
        _ => format!("{}", base + 9),
    }
}

/// The buffer with ANSI SGR escapes (for `cat` in a terminal).
fn to_ansi(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        let mut last = String::new();
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            let m = cell.modifier;
            let mut codes = vec!["0".to_string(), sgr_color(cell.fg, false), sgr_color(cell.bg, true)];
            for (flag, code) in [(Modifier::BOLD, "1"), (Modifier::DIM, "2"), (Modifier::ITALIC, "3"), (Modifier::UNDERLINED, "4"), (Modifier::REVERSED, "7")] {
                if m.contains(flag) {
                    codes.push(code.into());
                }
            }
            let sgr = format!("\x1b[{}m", codes.join(";"));
            if sgr != last {
                out.push_str(&sgr);
                last = sgr;
            }
            out.push_str(cell.symbol());
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

const PAGE_HEAD: &str = include_str!("tab_mockups_head.html");

#[test]
#[ignore = "writes mockup files; run explicitly"]
fn tab_mockups() {
    let dir = std::env::var("QSMXT_MOCKUP_DIR").unwrap_or_else(|_| "/scratch/user/uqaste15/src/tui-tab-mockups".into());
    std::fs::create_dir_all(&dir).unwrap();
    let mut html = String::from(PAGE_HEAD);

    html.push_str("<section class=\"legend\">");
    for style in TabStyle::ALL {
        let (name, text) = describe(style);
        let _ = write!(html, "<article data-style=\"{}\"><h3>{}</h3><p>{}</p></article>", style.slug(), esc(name), esc(text));
    }
    html.push_str("</section>\n");

    for sc in scenarios() {
        let _ = write!(html, "<section class=\"scenario\" id=\"{}\"><h2>{}</h2>", sc.slug, esc(sc.title));
        for (w, h) in SIZES {
            let _ = write!(html, "<h4>{w} × {h}</h4><div class=\"grid c{w}\">");
            for style in TabStyle::ALL {
                let mut app = App::new();
                (sc.setup)(&mut app);
                app.reset_view();
                let buf = render(&mut app, style, w, h);
                let stem = format!("{dir}/{}_{w}x{h}_{}", sc.slug, style.slug());
                std::fs::write(format!("{stem}.txt"), to_text(&buf)).unwrap();
                std::fs::write(format!("{stem}.ans"), to_ansi(&buf)).unwrap();
                let _ = write!(
                    html,
                    "<figure data-style=\"{}\"><figcaption>{}</figcaption><div class=\"scroll\">{}</div></figure>",
                    style.slug(),
                    esc(describe(style).0),
                    to_html(&buf)
                );
            }
            html.push_str("</div>");
        }
        html.push_str("</section>\n");
    }
    html.push_str("</main>\n<script>\nfor (const b of document.querySelectorAll('.filter button')) b.addEventListener('click', () => {\n  for (const x of document.querySelectorAll('.filter button')) x.setAttribute('aria-pressed', x === b);\n  const s = b.dataset.show;\n  for (const f of document.querySelectorAll('figure[data-style]')) f.hidden = s !== 'all' && f.dataset.style !== s && f.dataset.style !== 'current';\n});\n</script>\n");
    std::fs::write(format!("{dir}/index.html"), html).unwrap();
}
