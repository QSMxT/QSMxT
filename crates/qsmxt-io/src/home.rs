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

#[cfg(test)]
mod tests {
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
