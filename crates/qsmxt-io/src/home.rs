//! The user's home directory, QSMxT's folder in it, and `~` in paths the user types.

use std::path::PathBuf;

/// The user's home directory: `$HOME`, else `%USERPROFILE%` (Windows sets only that).
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

/// `~/.qsmxt`: the bundled tools, preferences and caches (the install scripts use it too).
pub fn qsmxt_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join(".qsmxt"))
}

/// QSMxT's folder in the platform's cache directory: `$XDG_CACHE_HOME/qsmxt`, else
/// `%LOCALAPPDATA%\qsmxt` on Windows, else `~/.cache/qsmxt`. What is kept here can be deleted at
/// any time (downloaded examples, the DICOM scan cache).
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("qsmxt"));
    }
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join("qsmxt"));
    }
    home_dir().map(|h| h.join(".cache").join("qsmxt"))
}

/// `path` with a leading `~` (alone, or before a path separator: `/`, and `\` on Windows) replaced
/// by the home directory. Anything else, or a `~` with no home directory, is left as it is.
pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with(std::path::is_separator) {
            if let Some(home) = home_dir() {
                let rest = rest.trim_start_matches(std::path::is_separator);
                return if rest.is_empty() { home } else { home.join(rest) };
            }
        }
    }
    PathBuf::from(path)
}

/// What `qsmxt update` and the TUI's update window say, and do nothing else, when QSMxT was
/// installed with winget: winget owns the files, and an update in place changes the executable's
/// hash, so `winget uninstall` refuses it and winget keeps offering the upgrade.
pub const WINGET_UPGRADE: &str = "QSMxT was installed with winget: run `winget upgrade QSMxT`";

/// Whether `exe` is inside one of winget's package folders, given the values of
/// `%LOCALAPPDATA%` and `%ProgramFiles%`: `<LOCALAPPDATA>\Microsoft\WinGet\Packages\` (a user
/// install) or `<ProgramFiles>\WinGet\Packages\` (a machine-wide one). Compared without regard
/// to case or the kind of slash, as Windows paths are.
pub fn in_winget_package(exe: &str, local_app_data: Option<&str>, program_files: Option<&str>) -> bool {
    let norm = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let exe = norm(exe);
    let roots = [
        local_app_data.map(|d| format!("{}\\microsoft\\winget\\packages\\", norm(d))),
        program_files.map(|d| format!("{}\\winget\\packages\\", norm(d))),
    ];
    roots.into_iter().flatten().any(|root| root.len() > "\\winget\\packages\\".len() && exe.starts_with(&root))
}

/// Whether this QSMxT runs from a winget package ([`in_winget_package`]). Always false off
/// Windows.
pub fn installed_with_winget() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let var = |k: &str| std::env::var(k).ok();
    in_winget_package(&exe.to_string_lossy(), var("LOCALAPPDATA").as_deref(), var("ProgramFiles").as_deref())
}

#[cfg(test)]
mod tests {
    /// A user or machine-wide winget package is recognised, whatever the case or slashes;
    /// another install, or a folder that only resembles winget's, is not.
    #[test]
    fn winget_packages_are_recognised_by_their_folder() {
        use super::in_winget_package as w;
        let (local, pf) = (Some(r"C:\Users\Ash\AppData\Local"), Some(r"C:\Program Files"));
        assert!(w(r"C:\Users\Ash\AppData\Local\Microsoft\WinGet\Packages\QSMxT.QSMxT_Microsoft.Winget.Source_8wekyb3d8bbwe\qsmxt.exe", local, pf));
        assert!(w(r"c:\users\ash\appdata\local\microsoft\winget\packages\QSMxT\qsmxt.exe", local, pf));
        assert!(w("C:/Program Files/WinGet/Packages/QSMxT.QSMxT/qsmxt.exe", local, pf));
        assert!(!w(r"C:\Users\Ash\.qsmxt\bin\qsmxt.exe", local, pf));
        assert!(!w(r"C:\Users\Ash\AppData\Local\Programs\QSMxT\qsmxt.exe", local, pf));
        assert!(!w(r"D:\Microsoft\WinGet\Packages\QSMxT\qsmxt.exe", local, pf));
        assert!(!w(r"C:\Users\Ash\AppData\Local\Microsoft\WinGet\Packages\QSMxT\qsmxt.exe", None, None));
    }

    use super::*;

    #[test]
    fn a_leading_tilde_is_the_home_directory() {
        let Some(home) = home_dir() else { return };
        assert_eq!(expand_tilde("~"), home);
        assert_eq!(expand_tilde("~/data/x"), home.join("data/x"));
        #[cfg(windows)]
        assert_eq!(expand_tilde(r"~\data"), home.join("data"));
        assert_eq!(expand_tilde("~user/x"), PathBuf::from("~user/x"));
        assert_eq!(expand_tilde("/abs/~/x"), PathBuf::from("/abs/~/x"));
        assert_eq!(qsmxt_dir(), Some(home.join(".qsmxt")));
    }
}
