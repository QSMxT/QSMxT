//! The installer the TUI's update window uses: the same download, check and install as
//! `qsmxt update --version`, reporting to the window instead of the terminal.

use super::{archive_name, detect_target, install_dir, install_release_reporting, ARCHIVE_EXT};
use qsmxt_io::release::versions::InstallEvent;

pub struct TuiInstaller;

impl qsmxt_tui::Installer for TuiInstaller {
    fn target(&self) -> String {
        detect_target()
            .map(str::to_string)
            .unwrap_or_else(|_| format!("{} {}", std::env::consts::OS, std::env::consts::ARCH))
    }

    fn asset_name(&self, tag: &str) -> String {
        archive_name(tag, &self.target(), ARCHIVE_EXT)
    }

    fn managed_by(&self) -> Option<String> {
        super::managed_elsewhere(qsmxt_io::home::installed_with_winget()).map(str::to_string)
    }

    fn install(&self, tag: &str, verified: bool, report: &mut dyn FnMut(InstallEvent)) -> Result<(), String> {
        #[cfg(target_os = "wasi")]
        if !tag.is_empty() {
            return Err(qsmxt_io::browser::unavailable_message("Installing a release", "the page always runs the version it serves"));
        }
        if let Some(message) = self.managed_by() {
            return Err(message);
        }
        // Without write access the installer falls back to sudo, whose password prompt the TUI
        // cannot show.
        let dir = install_dir().map_err(|e| e.to_string())?;
        if tempfile::Builder::new().prefix(".qsmxt-").tempfile_in(&dir).is_err() {
            return Err(format!(
                "QSMxT is installed in {}, which needs administrator rights to change. Quit and run \
                 `qsmxt update --version {}` in a terminal.",
                dir.display(),
                tag
            ));
        }
        install_release_reporting(tag, verified, report).map_err(|e| e.to_string())
    }
}
