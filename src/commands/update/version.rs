//! `qsmxt update --version <tag>` and `qsmxt update --list`: install a particular release, older
//! or newer than this one, through the same download and install as `qsmxt update`.

use super::{archive_name, install_release, ARCHIVE_EXT, CHECKSUMS_ASSET};
use crate::cli::UpdateArgs;
use qsmxt_io::error::QsmxtError;
use qsmxt_io::release::versions::{
    availability, below_floor_message, downgrade_warning, installable, is_downgrade, is_installable_version,
    is_running, normalise_tag, not_available_message, unverified_message, Availability,
};
use qsmxt_io::release::{fetch_all_releases, fetch_release_by_tag, PublishedRelease};
use std::io::{self, IsTerminal, Write};

fn err(msg: String) -> QsmxtError {
    QsmxtError::Update(msg)
}

/// Checks that `release` can be installed on `target`; returns whether its archive can be
/// checked against a `SHA256SUMS`.
fn check_installable(release: &PublishedRelease, target: &str, allow_unverified: bool) -> qsmxt_io::Result<bool> {
    match availability(release, &archive_name(&release.tag, target, ARCHIVE_EXT)) {
        Availability::Verified => Ok(true),
        Availability::Unverified if allow_unverified => Ok(false),
        Availability::Unverified => Err(err(format!(
            "{} Run again with --allow-unverified to install it anyway.",
            unverified_message(&release.tag)
        ))),
        Availability::NotForThisPlatform => Err(err(not_available_message(&release.tag, target))),
    }
}

/// `qsmxt update --list`: the releases `qsmxt update --version` can install, newest first.
pub fn list(current: &str, target: &str) -> qsmxt_io::Result<()> {
    println!("Fetching the list of releases...");
    let releases = fetch_all_releases()?;
    print!("{}", list_text(&releases, current, target));
    Ok(())
}

/// The lines `qsmxt update --list` prints for `releases` (already newest first).
pub fn list_text(releases: &[PublishedRelease], current: &str, target: &str) -> String {
    let mut out = String::new();
    for r in installable(releases) {
        let mut notes = Vec::new();
        if is_running(&r.tag, current) {
            notes.push("installed".to_string());
        }
        if r.prerelease {
            notes.push("pre-release".to_string());
        }
        match availability(r, &archive_name(&r.tag, target, ARCHIVE_EXT)) {
            Availability::NotForThisPlatform => notes.push(format!("not available for {}", target)),
            Availability::Unverified => notes.push(format!("no {}", CHECKSUMS_ASSET)),
            Availability::Verified => {}
        }
        if notes.is_empty() {
            out.push_str(&format!("{}\n", r.tag));
        } else {
            out.push_str(&format!("{:<10} ({})\n", r.tag, notes.join(", ")));
        }
    }
    out
}

/// `qsmxt update --version <tag>`.
pub fn install(requested: &str, args: &UpdateArgs, current: &str, target: &str) -> qsmxt_io::Result<()> {
    install_with(
        requested,
        args,
        current,
        target,
        io::stdin().is_terminal(),
        fetch_release_by_tag,
        ask,
        install_release,
    )
}

fn ask(question: &str) -> qsmxt_io::Result<bool> {
    print!("{} [y/N] ", question);
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(matches!(input.trim().to_lowercase().as_str(), "y" | "yes"))
}

/// [`install`] with the terminal check, the GitHub lookup, the question and the installer
/// injected, so the decisions can be tested without the network.
#[allow(clippy::too_many_arguments)]
pub(super) fn install_with(
    requested: &str,
    args: &UpdateArgs,
    current: &str,
    target: &str,
    interactive: bool,
    fetch: impl FnOnce(&str) -> qsmxt_io::Result<Option<PublishedRelease>>,
    confirm: impl FnOnce(&str) -> qsmxt_io::Result<bool>,
    install: impl FnOnce(&str, bool) -> qsmxt_io::Result<()>,
) -> qsmxt_io::Result<()> {
    let tag = normalise_tag(requested)
        .map_err(|e| err(format!("{} Run `qsmxt update --list` to see the releases.", e)))?;
    if !is_installable_version(&tag) {
        return Err(err(below_floor_message(&tag)));
    }
    println!("Current version: {}", current);

    if is_running(&tag, current) {
        println!("You are already running {}.", tag);
        return Ok(());
    }

    let release = fetch(&tag)?.ok_or_else(|| {
        err(format!("There is no QSMxT release {}. Run `qsmxt update --list` to see the releases.", tag))
    })?;
    let verified = check_installable(&release, target, args.allow_unverified)?;

    if is_downgrade(&tag, current) {
        println!("{}", downgrade_warning(&tag, current));
    }

    let question = format!("Install qsmxt {} in place of this qsmxt?", tag);
    let go = if args.yes {
        true
    } else if !interactive {
        return Err(err(format!(
            "Not installing {} without confirmation: there is no terminal to ask on. Add --yes \
             to install it.",
            tag
        )));
    } else {
        confirm(&question)?
    };
    if !go {
        println!("Update cancelled.");
        return Ok(());
    }
    install(&tag, verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use qsmxt_io::release::versions::V8_INSTALL_DOCS;
    use std::cell::RefCell;

    const TARGET: &str = "x86_64-apple-darwin";

    fn release(tag: &str, sums: bool) -> PublishedRelease {
        let mut assets = vec![archive_name(tag, TARGET, ARCHIVE_EXT)];
        if sums {
            assets.push(CHECKSUMS_ASSET.to_string());
        }
        PublishedRelease { tag: tag.to_string(), assets, prerelease: false, notes: String::new() }
    }

    fn args(extra: &[&str]) -> UpdateArgs {
        let mut argv = vec!["qsmxt", "update"];
        argv.extend_from_slice(extra);
        match crate::cli::Cli::try_parse_from(argv).unwrap().command {
            crate::cli::Command::Update(a) => a,
            other => panic!("parsed as {:?}", other),
        }
    }

    /// Runs `install_with` against a fake GitHub holding `published`; returns the result and
    /// what was installed (tag, verified).
    fn run(
        extra: &[&str],
        current: &str,
        interactive: bool,
        answer: bool,
        published: Option<PublishedRelease>,
    ) -> (qsmxt_io::Result<()>, Option<(String, bool)>) {
        let a = args(extra);
        let installed = RefCell::new(None);
        let result = install_with(
            a.version.as_deref().unwrap(),
            &a,
            current,
            TARGET,
            interactive,
            |_| Ok(published),
            |_| Ok(answer),
            |tag, verified| {
                *installed.borrow_mut() = Some((tag.to_string(), verified));
                Ok(())
            },
        );
        (result, installed.into_inner())
    }

    fn message(r: qsmxt_io::Result<()>) -> String {
        r.unwrap_err().to_string()
    }

    #[test]
    fn version_takes_a_tag_and_conflicts_with_main() {
        let a = args(&["--version", "12.2.0", "--yes", "--allow-unverified"]);
        assert_eq!(a.version.as_deref(), Some("12.2.0"));
        assert!(a.yes && a.allow_unverified && !a.list);
        assert!(args(&["--list"]).list);
        assert!(crate::cli::Cli::try_parse_from(["qsmxt", "update", "--version", "12.2.0", "--main"]).is_err());
        assert!(crate::cli::Cli::try_parse_from(["qsmxt", "update", "--list", "--main"]).is_err());
        assert!(crate::cli::Cli::try_parse_from(["qsmxt", "update", "--allow-unverified"]).is_err(),
            "--allow-unverified only means something with --version");
    }

    #[test]
    fn versions_before_v9_are_refused_with_the_8x_docs() {
        assert!(message(run(&["--version", "latest", "--yes"], "12.2.0", true, true, None).0).contains("--list"));
        let (result, installed) = run(&["--version", "8.3.4", "--yes"], "12.2.0", true, true, Some(release("v8.3.4", true)));
        assert!(message(result).contains(V8_INSTALL_DOCS));
        assert!(installed.is_none());
    }

    #[test]
    fn a_release_without_checksums_needs_allow_unverified() {
        let (result, installed) = run(&["--version", "9.21.0", "--yes"], "12.2.0", true, true, Some(release("v9.21.0", false)));
        let e = message(result);
        assert!(e.contains("--allow-unverified") && e.contains(CHECKSUMS_ASSET), "{e}");
        assert!(installed.is_none());

        let (result, installed) =
            run(&["--version", "9.21.0", "--yes", "--allow-unverified"], "12.2.0", true, true, Some(release("v9.21.0", false)));
        result.unwrap();
        assert_eq!(installed, Some(("v9.21.0".to_string(), false)));

        // A release that has a SHA256SUMS is still checked when --allow-unverified is given.
        let (result, installed) =
            run(&["--version", "12.1.0", "--yes", "--allow-unverified"], "12.2.0", true, true, Some(release("v12.1.0", true)));
        result.unwrap();
        assert_eq!(installed, Some(("v12.1.0".to_string(), true)));
    }

    #[test]
    fn the_archive_asked_for_is_the_tag_and_target_one() {
        assert_eq!(archive_name("v12.2.0", TARGET, "tar.gz"), "qsmxt-v12.2.0-x86_64-apple-darwin.tar.gz");
        let mut other_platform = release("v9.18.0", true);
        other_platform.assets = vec!["qsmxt-v9.18.0-aarch64-apple-darwin.tar.gz".into(), CHECKSUMS_ASSET.into()];
        let e = message(check_installable(&other_platform, TARGET, false).map(|_| ()));
        assert_eq!(e, format!("Update error: QSMxT v9.18.0 is not available for {TARGET}."));
    }

    #[test]
    fn an_unknown_release_points_to_the_list() {
        let (result, _) = run(&["--version", "9.12.0", "--yes"], "12.2.0", true, true, None);
        assert!(message(result).contains("qsmxt update --list"));
    }

    #[test]
    fn without_a_terminal_it_refuses_unless_yes() {
        let (result, installed) = run(&["--version", "12.1.0"], "12.2.0", false, true, Some(release("v12.1.0", true)));
        assert!(message(result).contains("--yes"));
        assert!(installed.is_none());

        let (result, installed) = run(&["--version", "12.1.0"], "12.2.0", true, false, Some(release("v12.1.0", true)));
        result.unwrap();
        assert!(installed.is_none(), "answering no installs nothing");

        let (result, installed) = run(&["--version", "12.1.0"], "12.2.0", true, true, Some(release("v12.1.0", true)));
        result.unwrap();
        assert_eq!(installed, Some(("v12.1.0".to_string(), true)));
    }

    #[test]
    fn the_running_version_is_not_reinstalled() {
        let (result, installed) = run(&["--version", "v12.2.0", "--yes"], "12.2.0", true, true, Some(release("v12.2.0", true)));
        result.unwrap();
        assert!(installed.is_none());
    }

    #[test]
    fn the_list_starts_at_v9_and_marks_the_installed_release() {
        let mut no_sums = release("v9.21.0", false);
        no_sums.prerelease = true;
        let mut elsewhere = release("v9.18.0", true);
        elsewhere.assets.retain(|a| a == CHECKSUMS_ASSET);
        let text = list_text(
            &[release("v12.2.0", true), release("v12.1.0", true), no_sums, elsewhere, release("v9.0.0", false), release("v8.3.4", false)],
            "12.1.0",
            TARGET,
        );
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines[0], "v12.2.0");
        assert_eq!(lines[1], "v12.1.0    (installed)");
        assert_eq!(lines[2], "v9.21.0    (pre-release, no SHA256SUMS)");
        assert_eq!(lines[3], format!("v9.18.0    (not available for {TARGET})"));
        assert_eq!(lines[4], "v9.0.0     (no SHA256SUMS)");
        assert_eq!(lines.len(), 5, "8.x is not listed");
    }
}
