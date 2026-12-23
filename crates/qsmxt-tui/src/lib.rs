//! QSMxT's terminal UI (`qsmxt tui`): the form, its tabs and pop-ups, drawn with ratatui.
//!
//! It builds a run's settings and options; the `qsmxt` binary starts the run ([`Outcome`]). What
//! the settings mean is the engine's, and the files are qsmxt-io's. It has no command-line parsing.

mod app;
mod browser;
mod clipboard;
mod command;
mod convert_task;
mod custom_pipelines;
mod form_from_config;
mod look;
mod mask_builder;
mod mask_viewer;
mod mouse;
mod pipeline_view;
mod pipelines_tab;
mod recommend;
mod settings_rows;
mod tabs;
mod task;
mod variants;
pub(crate) mod tips;
mod prefs;
mod session;
mod ui;
#[cfg(test)]
mod form_snapshots;
#[cfg(test)]
mod schema_parity;
#[cfg(any(test, feature = "testutils"))]
mod explore;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod browser_protocol_tests;
#[cfg(test)]
#[path = "../../../tests/support/snapshot.rs"]
mod snapshot;

/// What the binary's tests of the TUI against the command line use.
#[cfg(feature = "testutils")]
pub mod testutils {
    pub use super::app::{App, DICOM_MAPS};
    pub use super::command::{build_command_string, build_run_args, build_slurm_args, command_words, config_from_app};
    pub use super::explore::{build, explored, Act};
}

use std::io;

use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::{Backend, CrosstermBackend},
    Terminal,
};

use app::App;

/// A terminal for the TUI on `backend`, with its screen cleared. Ratatui draws only the cells that
/// differ from what it last drew, and it starts out believing the screen is blank, so any text
/// already on the screen stays wherever the first frame has a space. Some terminals (multiplexers,
/// web terminals) show the main screen's text on a freshly entered alternate screen, so clear it.
fn new_terminal<B: Backend>(backend: B) -> io::Result<Terminal<B>> {
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;
    Ok(terminal)
}

fn restore_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) {
    let _ = execute!(terminal.backend_mut(), DisableMouseCapture);
    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
}

/// What the TUI was left to do: nothing, build main, or start the run the form built. The binary
/// does it, as the `qsmxt update --main`, `qsmxt run` or `qsmxt slurm` it stands for. A Design
/// task ends with its pipeline saved (where) or discarded.
#[derive(Debug)]
pub enum Outcome {
    Quit,
    BuildMain,
    Run(command::RunOptions),
    Slurm(command::SlurmOptions),
    /// A Design task's Save and exit: the pipeline's name and file.
    PipelineSaved { name: String, path: std::path::PathBuf },
    /// A Design task's Discard: nothing was written.
    PipelineDiscarded,
    /// A Convert task's Convert and exit: the dataset, and whether to open it in `qsmxt tui` next.
    Converted { bids_dir: std::path::PathBuf, open_tui: bool, log: Vec<String> },
    /// A Convert task quit without converting; `failed`: why the last try failed, if one was made.
    ConvertQuit { failed: Option<String> },
}

pub use command::{RunOptions, SlurmOptions, SweepOptions};
pub use app::Installer;
pub use task::{TaskSpec, EXIT_DISCARDED};

/// Run the TUI until it is quit, and say what is left to do ([`Outcome`]). The update window
/// installs releases with `installer`.
/// With `bids_dir`, the Input tab starts on that BIDS directory (`qsmxt tui <dir>`).
pub fn run_tui(installer: std::sync::Arc<dyn Installer>, bids_dir: Option<std::path::PathBuf>) -> qsmxt_io::Result<Outcome> {
    run_task(installer, TaskSpec::Run { bids: bids_dir })
}

/// Run the TUI for a task ([`TaskSpec`]): `qsmxt tui`'s, or a subset of its tabs with its own
/// finish action ([`task`]). A pipeline the task cannot open is an error before the TUI starts.
pub fn run_task(installer: std::sync::Arc<dyn Installer>, spec: TaskSpec) -> qsmxt_io::Result<Outcome> {
    // A task other than Run has no launch checks, pop-ups or last session: it is started for
    // one job, often by another program.
    let run = matches!(spec, TaskSpec::Run { .. });
    let mut app = if run { App::new() } else { App::new_for_trial() };
    app.start_task(&spec).map_err(qsmxt_io::error::QsmxtError::Config)?;
    // Install panic hook to restore terminal on panic
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let _ = execute!(io::stdout(), DisableMouseCapture);
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        original_hook(panic);
    }));

    // Setup terminal
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    // Clicks and the wheel ([`mouse`]), unless the mouse is left to the terminal.
    if mouse::enabled() {
        execute!(stdout, EnableMouseCapture)?;
    }
    let mut terminal = new_terminal(CrosstermBackend::new(stdout))?;

    app.update.installer = Some(app::InstallerHandle(installer));
    app.advanced = prefs::advanced();
    if run && browser::launch_pop_ups() {
        app.tip_modal = prefs::basic_tip()
            .map(|tip| app::TipModal::new(tip, tips::enabled()))
            .or_else(|| tips::startup_tip().map(|tip| app::TipModal::new(tip, true)));
        // The last session, offered back (not in the browser, whose page opens the TUI on its data).
        app.offer_last_session();
    }

    // The page of the browser build, which can change the form ([`browser`]).
    let mut page = browser::PageLink::default();

    // The terminal is given back however the loop ends, an error included, before anything
    // else is printed: the run's log is written to the ordinary screen, not in raw mode.
    let left = event_loop(&mut terminal, &mut app, &mut page);
    restore_terminal(&mut terminal);
    let left = left?;
    if let Some(d) = &app.design {
        return Ok(match d.done.clone() {
            Some(task::Done::Saved { name, path }) => Outcome::PipelineSaved { name, path },
            _ => Outcome::PipelineDiscarded,
        });
    }
    if let Some(c) = &app.convert {
        return Ok(match c.ended.clone() {
            Some(convert_task::Ended::Converted { bids_dir, open_tui, log }) => Outcome::Converted { bids_dir, open_tui, log },
            Some(convert_task::Ended::Quit { failed }) => Outcome::ConvertQuit { failed },
            None => Outcome::ConvertQuit { failed: c.failed.clone() },
        });
    }
    if left == Left::Quit {
        return Ok(Outcome::Quit);
    }
    if left == Left::BuildMain {
        env_logger::Builder::new()
            .filter_level(log::LevelFilter::Info)
            .format_timestamp(None)
            .try_init()
            .ok();
        println!();
        return Ok(Outcome::BuildMain);
    }
    // F5 is refused while the settings are invalid ([`App::run_refusal`]), so these are the run's.
    let words = command::command_words(&app).map_err(qsmxt_io::error::QsmxtError::Config)?;
    let cmd_string = qsmxt_engine::command::to_shell(&words);
    page.run_started(&app, &cmd_string, words);
    // The browser build's page runs it (a process per run, each with its own memory): the TUI
    // leaves.
    if app.page_runs && app.form.execution_mode == 0 {
        println!("\n  The page runs: {}\n", cmd_string);
        return Ok(Outcome::Quit);
    }
    println!("\n  Running: {}\n", cmd_string);
    if app.form.execution_mode == 1 {
        // SLURM mode — init a simple logger for slurm output
        env_logger::Builder::new()
            .filter_level(log::LevelFilter::Info)
            .format_timestamp(None)
            .init();
        Ok(Outcome::Slurm(command::build_slurm_args(&app)?))
    } else {
        // Local mode — run::execute sets up its own tee logger
        Ok(Outcome::Run(command::build_run_args(&app)?))
    }
}

/// Why the TUI's loop ended.
#[derive(Debug, PartialEq)]
enum Left {
    Quit,
    BuildMain,
    Run,
}

/// Waits up to 100 ms for a key or mouse event (true) or, linked to a page, a page message (false).
fn wait_for_input(linked: bool) -> io::Result<bool> {
    if !linked {
        return crossterm::event::poll(std::time::Duration::from_millis(100));
    }
    let step = std::time::Duration::from_millis(5);
    for _ in 0..10 {
        if crossterm::event::poll(step)? {
            return Ok(true);
        }
        if qsmxt_io::page::page_wait(step) {
            return Ok(false);
        }
    }
    Ok(false)
}

/// Draw the form and handle events until it is quit, main is to be built or a run started.
fn event_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App, page: &mut browser::PageLink) -> io::Result<Left> {
    loop {
        poll_background(app);
        page.poll(app);

        // A change that creates a recommendation opens its pop-up (`recommend`).
        app.check_recommendations();
        // The state is brought up to date here, after the event and the background polls; the
        // frame only draws it.
        app.prepare_frame();
        terminal.draw(|f| {
            ui::draw(f, app);
            // The page's look, in the browser build once the page has sent its colours.
            look::finish(f.buffer_mut(), app);
        })?;
        page.sync(app);

        // Use poll with timeout so the UI refreshes during background scans; linked to a page
        // (qsmxt web), its messages are waited on too, in turns, so one is handled at once.
        if wait_for_input(cfg!(unix) && page.linked())? {
            let event = crossterm::event::read()?;
            if let crossterm::event::Event::Mouse(ev) = event {
                app.handle_mouse(ev);
            }
            if let crossterm::event::Event::Key(key) = event {
                // Windows delivers both Press and Release events for every
                // keystroke; only act on Press or every action fires twice.
                if key.kind == crossterm::event::KeyEventKind::Press {
                    app.handle_key(key);
                }
                // Copying goes through the terminal (OSC 52), so it works over SSH too.
                if let Some(text) = app.clipboard.take() {
                    let _ = clipboard::copy(terminal.backend_mut(), &text);
                }
            }
        }

        // Kept a second after each change, and at once on the way out.
        let leaving = app.should_quit || app.should_build_main || app.should_run;
        app.track_pipeline(leaving);
        app.keep_session(leaving);
        if app.should_quit {
            return Ok(Left::Quit);
        }
        // Main is built, and a run started, on the real terminal, where their output and any
        // sudo prompt are seen.
        if app.should_build_main {
            return Ok(Left::BuildMain);
        }
        if app.should_run {
            return Ok(Left::Run);
        }
    }
}

/// What changed in the background since the last frame: the launch-time checks, the DICOM scan
/// and conversion, the example dataset's download, and the BIDS directory's runs.
fn poll_background(app: &mut App) {
    // Pick up the launch-time release check and announcements, and open the pop-up that is
    // due (no-op once they have been handled).
    app.poll_launch_checks();
    // Always poll for background DICOM scan/convert completion
    app.dicom_state.poll_scan();
    // Resolve dcm2niix once for the availability indicator (cached).
    app.dicom_state.ensure_dcm2niix_checked();
    // Example-dataset fetch: on completion hand the dataset to BIDS mode, the same
    // way the DICOM conversion does.
    if let Some(dataset_dir) = app.example_state.poll() {
        app.form.bids_dir = dataset_dir.to_string_lossy().to_string();
        app.input_mode = app::InputMode::Bids;
        app.active_field = 0;
        app.form_scroll_offset = 0;
        app.filter_state.scanned_bids_dir = None;
    }
    let converted = app.dicom_state.poll_convert();
    // A Convert task's own: the `--subject` labels once scanned, and its end once converted.
    if app.convert.is_some() {
        app.poll_convert_task(converted);
    } else if let Some(bids_dir) = converted {
        if app.dicom_state.convert_status == app::ConvertStatus::Done {
            app.form.bids_dir = bids_dir.to_string_lossy().to_string();
            app.input_mode = app::InputMode::Bids;
            app.form_scroll_offset = 0;
            app.filter_state.scanned_bids_dir = None;
        }
    }

    // Rescan when on Input tab (BIDS mode auto-rescans; DICOM mode
    // only scans when explicitly triggered to avoid scanning partial paths)
    // A Design task's dataset (`--bids`) plans the Methods tab's graph on its runs.
    if (app.active_tab == 0 && app.input_mode == app::InputMode::Bids) || app.design.is_some() {
        let bids_dir = app.form.bids_dir.clone();
        app.filter_state.maybe_rescan(&bids_dir);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::{backend::{Backend, TestBackend}, buffer::Cell, widgets::Paragraph};

    /// Text left on the screen before the TUI starts must not show through the first frame's
    /// blank cells.
    #[test]
    fn first_frame_hides_text_already_on_screen() {
        let mut backend = TestBackend::new(20, 2);
        let mut old = Cell::default();
        old.set_symbol("x");
        let cells: Vec<(u16, u16, Cell)> = (0..2).flat_map(|y| (0..20).map(move |x| (x, y))).map(|(x, y)| (x, y, old.clone())).collect();
        backend.draw(cells.iter().map(|(x, y, c)| (*x, *y, c))).unwrap();

        let mut terminal = super::new_terminal(backend).unwrap();
        terminal.draw(|f| f.render_widget(Paragraph::new("a tip"), f.area())).unwrap();
        terminal.backend().assert_buffer_lines(["a tip               ", "                    "]);
    }
}
