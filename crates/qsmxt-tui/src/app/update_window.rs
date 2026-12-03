//! The update window: the releases (newest first) with the selected one's notes, installing any
//! of them, or building `main` for testers. It opens when the launch check finds a newer release,
//! and with `u` on the tab bar. The checks are `qsmxt update --version`'s
//! ([`qsmxt_io::release::versions`]); the install itself is the binary's ([`Installer`]).

use super::*;
use qsmxt_io::release::versions::{
    availability, container_versions_message, downgrade_warning, installable, is_downgrade, is_running,
    not_available_message, unverified_message, Availability, InstallEvent,
};
use qsmxt_io::release::PublishedRelease;

/// Installs a release for the update window. The binary provides it, so the TUI installs the
/// same archive, checked the same way, as `qsmxt update --version`.
pub trait Installer: Send + Sync {
    /// The platform the release archives are named for (`x86_64-apple-darwin`).
    fn target(&self) -> String;
    /// The archive a release publishes for this platform.
    fn asset_name(&self, tag: &str) -> String;
    /// Downloads, checks (when `verified`) and installs `tag`, reporting as it goes.
    fn install(&self, tag: &str, verified: bool, report: &mut dyn FnMut(InstallEvent)) -> Result<(), String>;
    /// Why this install is another package manager's to update (winget's), as the window says
    /// it in place of the release list; `None` when QSMxT updates itself.
    fn managed_by(&self) -> Option<String> {
        None
    }
}

/// The installer, held by the app (`Debug` for [`UpdateCheck`]).
#[derive(Clone)]
pub struct InstallerHandle(pub Arc<dyn Installer>);

impl std::fmt::Debug for InstallerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Installer")
    }
}

/// The releases, as fetched from GitHub (newest first), or why they could not be.
pub type ReleaseList = Result<Vec<PublishedRelease>, String>;

/// What the window installs from: a release, or `main` built from source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSource {
    Releases,
    Main,
}

/// Where the window is: choosing, confirming, installing, or showing how that went.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStep {
    Browse,
    /// The selected release's details (`!`).
    Details,
    /// Install `tag`? `button` 0 installs, 1 cancels; an unchecked download starts on Cancel.
    Confirm { tag: String, verified: bool, button: usize },
    /// Build main? `button` 0 builds, 1 cancels.
    ConfirmMain { button: usize },
    Installing { tag: String, done: u64, total: u64, notes: Vec<String> },
    Done { tag: String },
    /// Something that stops the install, as a sentence.
    Problem(String),
}

/// The update window ([`ModalKind::Update`]).
#[derive(Debug, Clone)]
pub struct UpdateModal {
    /// The newer release the launch check found, when that is what opened the window.
    pub newer: Option<String>,
    pub source: UpdateSource,
    /// The selected row: a release, or the last row (8.x and earlier).
    pub cursor: usize,
    /// The first row shown: the list scrolls only when the cursor would leave the window.
    pub offset: std::cell::Cell<usize>,
    pub notes_scroll: u16,
    pub step: UpdateStep,
}

impl UpdateModal {
    pub fn new(newer: Option<String>) -> Self {
        UpdateModal {
            newer,
            source: UpdateSource::Releases,
            cursor: 0,
            offset: std::cell::Cell::new(0),
            notes_scroll: 0,
            step: UpdateStep::Browse,
        }
    }
}

/// A row of the release list.
pub enum UpdateRow<'a> {
    Release(&'a PublishedRelease),
    /// 8.x and earlier, which `qsmxt update` cannot install.
    Older,
}

impl UpdateCheck {
    /// The rows of the release list: the installable releases, then 8.x and earlier.
    pub fn rows(&self) -> Vec<UpdateRow<'_>> {
        let mut rows: Vec<_> = match &self.releases {
            Some(Ok(list)) => installable(list).map(UpdateRow::Release).collect(),
            _ => return Vec::new(),
        };
        rows.push(UpdateRow::Older);
        rows
    }

    /// The newest release that is not a pre-release.
    pub fn latest(&self) -> Option<&str> {
        match &self.releases {
            Some(Ok(list)) => installable(list).find(|r| !r.prerelease).map(|r| r.tag.as_str()),
            _ => None,
        }
    }

    /// Whether `release` has an archive for this platform, and a `SHA256SUMS` for it.
    pub fn availability(&self, release: &PublishedRelease) -> Availability {
        match &self.installer {
            Some(i) => availability(release, &i.0.asset_name(&release.tag)),
            // Without an installer nothing can be installed; say so when it is tried.
            None => availability(release, ""),
        }
    }

    pub fn target(&self) -> String {
        self.installer.as_ref().map(|i| i.0.target()).unwrap_or_else(|| "this platform".to_string())
    }
}

impl App {
    /// Open the update window (`u` on the tab bar, or the launch check finding `newer`), and
    /// fetch the releases unless they are in already.
    pub fn open_update_window(&mut self, newer: Option<String>) {
        self.status_message = None;
        self.error_message = None;
        let mut modal = UpdateModal::new(newer);
        if let Some(latest) = modal.newer.as_deref() {
            if let Some(i) = self.update.rows().iter().position(|r| matches!(r, UpdateRow::Release(r) if r.tag == latest)) {
                modal.cursor = i;
            }
        }
        // An install another package manager owns is updated there: the window says how, and
        // offers nothing to install.
        if let Some(message) = self.managed_by() {
            modal.step = UpdateStep::Problem(message);
            self.update.modal = Some(modal);
            return;
        }
        self.update.modal = Some(modal);
        if self.update.releases.is_none() && self.update.list.finished() {
            self.update.list = ReleaseListState::start();
        }
    }

    /// Take what the background jobs of the update window sent: the release list, and the
    /// install's progress. Called once per frame.
    pub fn poll_update_window(&mut self) {
        if let Some(list) = self.update.list.poll() {
            self.update.releases = Some(list);
            // The launch check's release is selected once the list is in.
            if let Some(m) = self.update.modal.as_mut() {
                if let (Some(newer), Some(Ok(list))) = (m.newer.clone(), &self.update.releases) {
                    if let Some(i) = installable(list).position(|r| r.tag == newer) {
                        m.cursor = i;
                    }
                }
            }
        }
        let Some(rx) = self.update.install.as_ref() else { return };
        let Some(m) = self.update.modal.as_mut() else { return };
        loop {
            match rx.try_recv() {
                Ok(InstallMessage::Event(event)) => {
                    if let UpdateStep::Installing { done, total, notes, .. } = &mut m.step {
                        match event {
                            InstallEvent::Progress { done: d, total: t } => (*done, *total) = (d, t),
                            InstallEvent::Note(n) => notes.push(n),
                        }
                    }
                }
                Ok(InstallMessage::Finished(result)) => {
                    let tag = match &m.step {
                        UpdateStep::Installing { tag, .. } => tag.clone(),
                        _ => String::new(),
                    };
                    m.step = match result {
                        Ok(()) => UpdateStep::Done { tag },
                        Err(e) => UpdateStep::Problem(e),
                    };
                    self.update.install = None;
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    m.step = UpdateStep::Problem("The installer stopped without saying why.".to_string());
                    self.update.install = None;
                    return;
                }
            }
        }
    }

    /// Keys in the update window.
    pub fn handle_update_modal_key(&mut self, key: KeyEvent) {
        let Some(step) = self.update.modal.as_ref().map(|m| m.step.clone()) else { return };
        match step {
            UpdateStep::Browse => self.update_browse_key(key),
            UpdateStep::Details | UpdateStep::Problem(_) => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('!') | KeyCode::Char('q')) {
                    // An install another package manager owns has nothing to browse: the window closes.
                    if self.managed_by().is_some() {
                        self.update.modal = None;
                    } else {
                        self.set_update_step(UpdateStep::Browse);
                    }
                }
            }
            UpdateStep::Confirm { tag, verified, button } => match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                    self.set_update_step(UpdateStep::Confirm { tag, verified, button: 1 - button });
                }
                KeyCode::Enter if button == 0 => self.start_install(tag, verified),
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => self.set_update_step(UpdateStep::Browse),
                _ => {}
            },
            UpdateStep::ConfirmMain { button } => match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                    self.set_update_step(UpdateStep::ConfirmMain { button: 1 - button });
                }
                KeyCode::Enter if button == 0 => {
                    self.update.modal = None;
                    self.should_build_main = true;
                }
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => self.set_update_step(UpdateStep::Browse),
                _ => {}
            },
            // The install cannot be stopped halfway; the window waits for it.
            UpdateStep::Installing { .. } => {}
            UpdateStep::Done { .. } => match key.code {
                KeyCode::Char('q') => self.should_quit = true,
                KeyCode::Esc | KeyCode::Enter => self.update.modal = None,
                _ => {}
            },
        }
    }

    /// Why this install is updated by another package manager ([`Installer::managed_by`]).
    fn managed_by(&self) -> Option<String> {
        self.update.installer.as_ref().and_then(|i| i.0.managed_by())
    }

    fn set_update_step(&mut self, step: UpdateStep) {
        if let Some(m) = self.update.modal.as_mut() {
            m.step = step;
        }
    }

    fn update_browse_key(&mut self, key: KeyEvent) {
        let rows = self.update.rows().len();
        let Some(m) = self.update.modal.as_mut() else { return };
        let releases = m.source == UpdateSource::Releases;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.update.modal = None,
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                m.source = if releases { UpdateSource::Main } else { UpdateSource::Releases };
            }
            KeyCode::Up | KeyCode::Char('k') if releases => {
                m.cursor = m.cursor.saturating_sub(1);
                m.notes_scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') if releases => {
                m.cursor = (m.cursor + 1).min(rows.saturating_sub(1));
                m.notes_scroll = 0;
            }
            KeyCode::Home if releases => (m.cursor, m.notes_scroll) = (0, 0),
            KeyCode::End if releases => (m.cursor, m.notes_scroll) = (rows.saturating_sub(1), 0),
            KeyCode::PageDown => m.notes_scroll = m.notes_scroll.saturating_add(10),
            KeyCode::PageUp => m.notes_scroll = m.notes_scroll.saturating_sub(10),
            KeyCode::Char('!') if releases && rows > 0 => m.step = UpdateStep::Details,
            KeyCode::Char('r') if matches!(self.update.releases, Some(Err(_))) => {
                self.update.releases = None;
                self.update.list = ReleaseListState::start();
            }
            KeyCode::Enter if !releases => m.step = UpdateStep::ConfirmMain { button: 1 },
            KeyCode::Enter => {
                let cursor = m.cursor;
                let step = self.choose_release(cursor);
                self.set_update_step(step);
            }
            _ => {}
        }
    }

    /// What choosing release row `cursor` leads to: its confirmation, or why it cannot be
    /// installed.
    fn choose_release(&self, cursor: usize) -> UpdateStep {
        let current = qsmxt_io::release::current_version();
        match self.update.rows().get(cursor) {
            None => UpdateStep::Browse,
            Some(UpdateRow::Older) => UpdateStep::Problem(container_versions_message()),
            Some(UpdateRow::Release(r)) if is_running(&r.tag, current) => {
                UpdateStep::Problem(format!("You are running {} already.", r.tag))
            }
            Some(UpdateRow::Release(r)) => match self.update.availability(r) {
                Availability::NotForThisPlatform => UpdateStep::Problem(not_available_message(&r.tag, &self.update.target())),
                Availability::Verified => UpdateStep::Confirm { tag: r.tag.clone(), verified: true, button: 0 },
                Availability::Unverified => UpdateStep::Confirm { tag: r.tag.clone(), verified: false, button: 1 },
            },
        }
    }

    /// Install `tag` on a background thread; [`Self::poll_update_window`] shows how it goes.
    fn start_install(&mut self, tag: String, verified: bool) {
        let Some(installer) = self.update.installer.clone() else {
            return self.set_update_step(UpdateStep::Problem(format!(
                "Installing from here is not available. Quit and run `qsmxt update --version {}`.",
                tag
            )));
        };
        let (tx, rx) = mpsc::channel();
        let thread_tag = tag.clone();
        std::thread::spawn(move || {
            let events = tx.clone();
            let result = installer.0.install(&thread_tag, verified, &mut |e| {
                let _ = events.send(InstallMessage::Event(e));
            });
            let _ = tx.send(InstallMessage::Finished(result));
        });
        self.update.install = Some(rx);
        self.set_update_step(UpdateStep::Installing { tag, done: 0, total: 0, notes: Vec::new() });
    }
}

/// What the install thread sends the window.
#[derive(Debug)]
pub enum InstallMessage {
    Event(InstallEvent),
    Finished(Result<(), String>),
}

/// The lines the confirmation shows for installing `tag` over `current`.
pub fn confirm_lines(tag: &str, verified: bool, current: &str) -> Vec<String> {
    let mut lines = vec![format!("Install qsmxt {} in place of this qsmxt?", tag)];
    if is_downgrade(tag, current) {
        lines.push(downgrade_warning(tag, current));
    }
    if !verified {
        lines.push(unverified_message(tag));
    }
    lines
}

/// The background fetch of the release list.
pub type ReleaseListState = Background<ReleaseList>;

impl ReleaseListState {
    /// Tests never fetch; they set the list.
    pub fn start() -> Self {
        #[cfg(not(test))]
        {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(qsmxt_io::release::fetch_all_releases().map_err(|e| e.to_string()));
            });
            Self { receiver: Some(rx), done: false }
        }
        #[cfg(test)]
        Self::disabled()
    }
}
