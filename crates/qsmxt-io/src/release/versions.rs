//! Choosing a particular release to install, older or newer than the running one: what
//! `qsmxt update --version` / `--list` and the TUI's update window both check.

use super::{compare_versions, PublishedRelease, DEV_VERSION};
use crate::version::strip_v;
use std::cmp::Ordering;

/// The oldest release `qsmxt update` can install: the first single-binary QSMxT.
pub const OLDEST_INSTALLABLE: &str = "v9.0.0";

/// Where the installation of the 8.x line (containers, Neurodesk) is documented.
pub const V8_INSTALL_DOCS: &str = "https://qsmxt.github.io/QSMxT/v8/installation";

/// Name of the checksum manifest the release workflow attaches to every release.
/// One `<sha256>  <asset>` line per archive, in `sha256sum` format.
pub const CHECKSUMS_ASSET: &str = "SHA256SUMS";

/// The release tag for what the user typed: `12.2.0` and `v12.2.0` both name `v12.2.0`.
pub fn normalise_tag(requested: &str) -> Result<String, String> {
    let tag = format!("v{}", strip_v(requested.trim()));
    if compare_versions(&tag, &tag).is_none() {
        return Err(format!("'{}' is not a QSMxT version; give one such as 12.2.0.", requested.trim()));
    }
    Ok(tag)
}

/// Can `qsmxt update` install `tag` at all? Not before [`OLDEST_INSTALLABLE`].
pub fn is_installable_version(tag: &str) -> bool {
    // Some early tags are bare dates (`210528`), which would otherwise read as version 210528.
    strip_v(tag).contains('.') && compare_versions(tag, OLDEST_INSTALLABLE).is_some_and(|o| o != Ordering::Less)
}

/// Why versions older than [`OLDEST_INSTALLABLE`] cannot be installed, and where to go instead.
pub fn container_versions_message() -> String {
    format!(
        "`qsmxt update` installs {} or newer. QSMxT 8.x and earlier run from container images \
         (Neurodesk, Docker or Apptainer): see {}",
        OLDEST_INSTALLABLE, V8_INSTALL_DOCS
    )
}

/// [`container_versions_message`] for a requested `tag`.
pub fn below_floor_message(tag: &str) -> String {
    format!("QSMxT {} cannot be installed this way. {}", tag, container_versions_message())
}

/// What an installer reports while it works, for a front end to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallEvent {
    /// Bytes of the archive downloaded so far, and its size (0 when not known).
    Progress { done: u64, total: u64 },
    /// A step done or a warning, as a sentence.
    Note(String),
}

/// Is installing `tag` over `current` a downgrade? Never for a development build, which has no
/// release to compare with.
pub fn is_downgrade(tag: &str, current: &str) -> bool {
    strip_v(current) != DEV_VERSION && compare_versions(tag, current) == Some(Ordering::Less)
}

/// Is `tag` the release that is running?
pub fn is_running(tag: &str, current: &str) -> bool {
    strip_v(current) != DEV_VERSION && compare_versions(tag, current) == Some(Ordering::Equal)
}

/// What is said before installing an older release.
pub fn downgrade_warning(tag: &str, current: &str) -> String {
    format!(
        "{} is older than {}. Older versions may not read settings files written by newer ones. \
         Run `qsmxt update` to return to the latest release.",
        tag,
        format_args!("v{}", strip_v(current))
    )
}

/// Whether a release can be installed here, given the archive name for this platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The archive is there, with a `SHA256SUMS` to check it against.
    Verified,
    /// The archive is there, but the release has no `SHA256SUMS`.
    Unverified,
    /// No archive for this platform.
    NotForThisPlatform,
}

pub fn availability(release: &PublishedRelease, asset: &str) -> Availability {
    if !release.has_asset(asset) {
        Availability::NotForThisPlatform
    } else if release.has_asset(CHECKSUMS_ASSET) {
        Availability::Verified
    } else {
        Availability::Unverified
    }
}

pub fn not_available_message(tag: &str, target: &str) -> String {
    format!("QSMxT {} is not available for {}.", tag, target)
}

pub fn unverified_message(tag: &str) -> String {
    format!("QSMxT {} was published without a {} file, so its download cannot be checked.", tag, CHECKSUMS_ASSET)
}

/// The releases `qsmxt update` can install, from a list already sorted newest first.
pub fn installable(releases: &[PublishedRelease]) -> impl Iterator<Item = &PublishedRelease> {
    releases.iter().filter(|r| is_installable_version(&r.tag))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, assets: &[&str]) -> PublishedRelease {
        PublishedRelease {
            tag: tag.into(),
            assets: assets.iter().map(|a| a.to_string()).collect(),
            prerelease: false,
            notes: String::new(),
        }
    }

    #[test]
    fn a_version_with_or_without_v_names_the_same_tag() {
        assert_eq!(normalise_tag("12.2.0").unwrap(), "v12.2.0");
        assert_eq!(normalise_tag("v12.2.0").unwrap(), "v12.2.0");
        assert_eq!(normalise_tag(" 9.22.0 ").unwrap(), "v9.22.0");
        assert!(normalise_tag("latest").is_err());
        assert!(normalise_tag("").is_err());
    }

    #[test]
    fn versions_before_v9_cannot_be_installed() {
        assert!(!is_installable_version("v8.3.4"));
        assert!(!is_installable_version("nightly"));
        assert!(!is_installable_version("210528"), "an early date tag is not version 210528");
        assert!(is_installable_version("v9.0.0"));
        assert!(is_installable_version("v12.2.0"));
        let msg = below_floor_message("v8.3.4");
        assert!(msg.contains(V8_INSTALL_DOCS) && msg.contains("v9.0.0"));
    }

    #[test]
    fn downgrades_and_the_running_release_are_recognised() {
        assert!(is_downgrade("v12.1.0", "12.2.0"));
        assert!(is_downgrade("v9.22.0", "v10.0.0"));
        assert!(!is_downgrade("v12.2.0", "12.1.0"));
        assert!(!is_downgrade("v12.2.0", "12.2.0"));
        assert!(!is_downgrade("v9.0.0", DEV_VERSION), "a development build has no release to compare with");
        assert!(is_running("v12.2.0", "12.2.0") && !is_running("v12.2.0", DEV_VERSION));
    }

    #[test]
    fn availability_follows_the_release_assets() {
        let a = "qsmxt-v9.21.0-x86_64-apple-darwin.tar.gz";
        assert_eq!(availability(&release("v9.21.0", &[a, CHECKSUMS_ASSET]), a), Availability::Verified);
        assert_eq!(availability(&release("v9.21.0", &[a]), a), Availability::Unverified);
        assert_eq!(availability(&release("v9.21.0", &[CHECKSUMS_ASSET]), a), Availability::NotForThisPlatform);
    }

    #[test]
    fn only_releases_from_v9_are_installable() {
        let all = [release("v12.2.0", &[]), release("v9.0.0", &[]), release("v8.3.4", &[])];
        let tags: Vec<_> = installable(&all).map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["v12.2.0", "v9.0.0"]);
    }
}
