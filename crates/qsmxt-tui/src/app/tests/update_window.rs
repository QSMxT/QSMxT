//! The update window: the release list, choosing and confirming a release, the install's
//! progress, building main, and fetch errors. The releases and the installer are fakes.

use super::*;
use qsmxt_io::release::versions::{InstallEvent, CHECKSUMS_ASSET, V8_INSTALL_DOCS};
use qsmxt_io::release::PublishedRelease;
use std::sync::Mutex;

const TARGET: &str = "x86_64-apple-darwin";

/// Records what it was asked to install.
struct FakeInstaller(Mutex<Vec<(String, bool)>>);

impl Installer for FakeInstaller {
    fn target(&self) -> String {
        TARGET.to_string()
    }
    fn asset_name(&self, tag: &str) -> String {
        format!("qsmxt-{tag}-{TARGET}.tar.gz")
    }
    fn install(&self, tag: &str, verified: bool, report: &mut dyn FnMut(InstallEvent)) -> Result<(), String> {
        report(InstallEvent::Progress { done: 5, total: 10 });
        report(InstallEvent::Note("Verified.".into()));
        self.0.lock().unwrap().push((tag.to_string(), verified));
        Ok(())
    }
}

fn release(tag: &str, archive: bool, sums: bool) -> PublishedRelease {
    let mut assets = Vec::new();
    if archive {
        assets.push(format!("qsmxt-{tag}-{TARGET}.tar.gz"));
    }
    if sums {
        assets.push(CHECKSUMS_ASSET.to_string());
    }
    PublishedRelease { tag: tag.into(), assets, prerelease: false, notes: format!("## {tag}\n- **New** things") }
}

/// GitHub's list as fetched: newest first, with an 8.x release at the end.
fn releases() -> Vec<PublishedRelease> {
    vec![
        release("v12.2.0", true, true),
        release("v12.1.0", true, true),
        release("v9.21.0", true, false),
        release("v9.18.0", false, true),
        release("v8.3.4", false, false),
    ]
}

/// The window open on the releases, with the fake installer.
fn window() -> (App, Arc<FakeInstaller>) {
    let mut app = App::new();
    app.update.state = UpdateState::disabled();
    let installer = Arc::new(FakeInstaller(Mutex::new(Vec::new())));
    app.update.installer = Some(InstallerHandle(installer.clone()));
    app.update.releases = Some(Ok(releases()));
    app.open_update_window(None);
    (app, installer)
}

fn step(app: &App) -> UpdateStep {
    app.update.modal.as_ref().expect("the window is open").step.clone()
}

/// Select release row `i` and press Enter.
fn choose(app: &mut App, i: usize) {
    app.handle_key(key(KeyCode::Home));
    for _ in 0..i {
        app.handle_key(key(KeyCode::Down));
    }
    app.handle_key(key(KeyCode::Enter));
}

/// Poll until the background install has finished.
fn finish_install(app: &mut App) {
    for _ in 0..200 {
        app.poll_update_window();
        if !matches!(step(app), UpdateStep::Installing { .. }) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the install did not finish");
}

#[test]
fn releases_are_listed_newest_first_with_older_versions_last() {
    let (app, _) = window();
    let rows: Vec<_> = app.update.rows().iter().map(|r| match r {
        UpdateRow::Release(r) => r.tag.clone(),
        UpdateRow::Older => "older".to_string(),
    }).collect();
    assert_eq!(rows, ["v12.2.0", "v12.1.0", "v9.21.0", "v9.18.0", "older"]);
    assert_eq!(app.update.latest(), Some("v12.2.0"));
}

#[test]
fn a_checked_release_is_confirmed_then_installed_in_the_background() {
    let (mut app, installer) = window();
    choose(&mut app, 1);
    assert_eq!(step(&app), UpdateStep::Confirm { tag: "v12.1.0".into(), verified: true, button: 0 });
    app.handle_key(key(KeyCode::Enter));
    assert!(matches!(step(&app), UpdateStep::Installing { .. }));
    // The install cannot be closed halfway.
    app.handle_key(key(KeyCode::Esc));
    assert!(app.update.modal.is_some());
    finish_install(&mut app);
    assert_eq!(step(&app), UpdateStep::Done { tag: "v12.1.0".into() });
    assert_eq!(*installer.0.lock().unwrap(), [("v12.1.0".to_string(), true)]);
    app.handle_key(key(KeyCode::Esc));
    assert!(app.update.modal.is_none());
}

/// A release without SHA256SUMS starts on Cancel: installing it unchecked is a deliberate choice.
#[test]
fn an_unchecked_release_needs_an_explicit_choice() {
    let (mut app, installer) = window();
    choose(&mut app, 2);
    assert_eq!(step(&app), UpdateStep::Confirm { tag: "v9.21.0".into(), verified: false, button: 1 });
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(step(&app), UpdateStep::Browse, "Enter on Cancel goes back");
    assert!(installer.0.lock().unwrap().is_empty());

    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Enter));
    finish_install(&mut app);
    assert_eq!(*installer.0.lock().unwrap(), [("v9.21.0".to_string(), false)]);
}

#[test]
fn a_release_without_an_archive_for_this_platform_is_refused() {
    let (mut app, installer) = window();
    choose(&mut app, 3);
    let UpdateStep::Problem(msg) = step(&app) else { panic!("expected a refusal") };
    assert_eq!(msg, format!("QSMxT v9.18.0 is not available for {TARGET}."));
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(step(&app), UpdateStep::Browse);
    assert!(installer.0.lock().unwrap().is_empty());
}

#[test]
fn older_versions_point_to_the_container_images() {
    let (mut app, _) = window();
    app.handle_key(key(KeyCode::End));
    app.handle_key(key(KeyCode::Enter));
    let UpdateStep::Problem(msg) = step(&app) else { panic!("expected a refusal") };
    assert!(msg.contains(V8_INSTALL_DOCS) && msg.contains("v9.0.0"), "{msg}");
}

#[test]
fn the_confirmation_warns_about_a_downgrade_and_an_unchecked_download() {
    let lines = confirm_lines("v12.1.0", false, "12.2.0").join(" ");
    assert!(lines.contains("may not read settings files"), "{lines}");
    assert!(lines.contains("`qsmxt update`"), "{lines}");
    assert!(lines.contains(CHECKSUMS_ASSET), "{lines}");
    assert_eq!(confirm_lines("v12.2.0", true, "12.1.0").len(), 1, "an upgrade only asks");
}

#[test]
fn main_is_built_after_leaving_the_tui() {
    let (mut app, _) = window();
    app.handle_key(key(KeyCode::Right));
    assert_eq!(app.update.modal.as_ref().unwrap().source, UpdateSource::Main);
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(step(&app), UpdateStep::ConfirmMain { button: 1 }, "starts on Cancel");
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Enter));
    assert!(app.should_build_main);
    assert!(app.update.modal.is_none());
}

#[test]
fn a_failed_fetch_can_be_retried() {
    let (mut app, _) = window();
    app.update.releases = Some(Err("GitHub's limit on requests from this address is used up for now.".into()));
    assert!(app.update.rows().is_empty());
    app.handle_key(key(KeyCode::Char('r')));
    assert!(app.update.releases.is_none(), "fetching again");
    assert!(app.update.modal.is_some());
}

#[test]
fn u_on_the_tab_bar_opens_the_window() {
    let mut app = App::new();
    app.tab_focus = true;
    app.handle_key(key(KeyCode::Char('u')));
    let m = app.update.modal.as_ref().expect("the window opens");
    assert!(m.newer.is_none());
    app.handle_key(key(KeyCode::Esc));
    assert!(app.update.modal.is_none());
}

/// The launch check opens the window on the release it found.
#[test]
fn the_launch_check_opens_the_window_on_the_new_release() {
    let mut app = App::new();
    app.update.releases = Some(Ok(releases()));
    app.update.state = UpdateState::ready(Some(qsmxt_io::release::check::UpdateInfo {
        tag: "v12.1.0".into(),
        html_url: "https://example.com/r".into(),
    }));
    app.announcements.state = NewsState::disabled();
    app.poll_launch_checks();
    let m = app.update.modal.as_ref().expect("the window opens");
    assert_eq!(m.newer.as_deref(), Some("v12.1.0"));
    assert_eq!(m.cursor, 1);
}

/// While the window is up it owns the keyboard: keys must not reach the form underneath.
#[test]
fn the_window_captures_input_from_the_form() {
    let (mut app, _) = window();
    app.active_tab = TAB_EXECUTION;
    let before = app.active_field;
    app.handle_key(key(KeyCode::Down));
    assert_eq!(app.active_field, before, "the form must not move behind the window");
    assert_eq!(app.update.modal.as_ref().unwrap().cursor, 1);
}

/// An install winget owns (`qsmxt-io`'s `WINGET_UPGRADE`).
struct WingetInstaller;

impl Installer for WingetInstaller {
    fn target(&self) -> String {
        TARGET.to_string()
    }
    fn asset_name(&self, tag: &str) -> String {
        format!("qsmxt-{tag}-{TARGET}.tar.gz")
    }
    fn install(&self, _tag: &str, _verified: bool, _report: &mut dyn FnMut(InstallEvent)) -> Result<(), String> {
        panic!("an install winget owns is never updated in place");
    }
    fn managed_by(&self) -> Option<String> {
        Some(qsmxt_io::home::WINGET_UPGRADE.to_string())
    }
}

/// Under a winget install the window says to upgrade with winget, offers nothing to install,
/// and installs nothing whatever is pressed.
#[test]
fn a_winget_install_is_upgraded_with_winget() {
    let mut app = App::new();
    app.update.state = UpdateState::disabled();
    app.update.installer = Some(InstallerHandle(Arc::new(WingetInstaller)));
    app.update.releases = Some(Ok(releases()));
    app.open_update_window(Some("v12.2.0".into()));
    assert_eq!(step(&app), UpdateStep::Problem(qsmxt_io::home::WINGET_UPGRADE.to_string()));
    for k in [KeyCode::Enter, KeyCode::Down, KeyCode::Enter, KeyCode::Enter] {
        app.handle_key(key(k));
    }
    assert!(app.update.modal.as_ref().is_none_or(|m| !matches!(m.step, UpdateStep::Installing { .. } | UpdateStep::Done { .. })));
}
