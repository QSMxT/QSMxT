//! Release-asset contract guard: every `qsmxt update` ever shipped must keep working.
//!
//! The updaters in v9.0.0 through v9.22.0 are frozen in users' binaries. They do not
//! list a release's assets; they ask `GET /repos/QSMxT/QSMxT/releases/latest` for
//! `tag_name`, treat any tag different from their own version as an update, and then
//! fetch one hard-coded URL:
//!
//! ```text
//! https://github.com/QSMxT/QSMxT/releases/download/<tag>/qsmxt-<tag>-<target>.<ext>
//! ```
//!
//! with `<ext>` = `tar.gz` (extracted with `tar xzf`) or, on Windows, `zip` (extracted
//! with `Expand-Archive`). They then expect `qsmxt` / `qsmxt.exe` at the archive ROOT
//! (and copy `dcm2niix` / `dcm2niix.exe` from the root into ~/.qsmxt/bin if present).
//! The targets they ask for are fixed per platform (see `OLD_UPDATER_TARGETS`).
//!
//! So `.github/workflows/release.yml` must keep producing exactly those archive names,
//! formats and layout for those targets, or every older install is stranded with no way
//! to update. Extra assets (such as `SHA256SUMS`) are invisible to old updaters and are
//! fine. This test is textual: it reads release.yml and fails if the packaging lines old
//! updaters depend on change. If you must change them, keep publishing a compatible
//! archive alongside the new one.

const RELEASE_YML: &str = include_str!("../.github/workflows/release.yml");
const UPDATE_RS: &str = include_str!("../src/commands/update.rs");

/// Targets the v9.0.0..=v9.22.0 updaters request (their `detect_target()`): Linux x86_64
/// asks for musl, Linux aarch64 for gnu. Windows on ARM was never supported by them.
const OLD_UPDATER_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

fn matrix_targets() -> Vec<String> {
    RELEASE_YML
        .lines()
        .filter_map(|l| l.trim().strip_prefix("- target:"))
        .map(|t| t.trim().to_string())
        .collect()
}

/// Lines of the named step's `run:` block (up to the next step).
fn step_body(name: &str) -> String {
    let start = RELEASE_YML
        .find(&format!("- name: {}", name))
        .unwrap_or_else(|| panic!("release.yml has no step named {:?}", name));
    let rest = &RELEASE_YML[start + 1..];
    let end = rest.find("\n      - ").unwrap_or(rest.len());
    rest[..end].to_string()
}

#[test]
fn release_builds_every_target_old_updaters_request() {
    let targets = matrix_targets();
    for t in OLD_UPDATER_TARGETS {
        assert!(
            targets.iter().any(|m| m == t),
            "release.yml no longer builds {t}; qsmxt v9.x installs on that platform \
             request qsmxt-<tag>-{t}.* and could never update again"
        );
    }
}

#[test]
fn current_updater_targets_are_built() {
    // The updater in this tree must also only ask for archives the release publishes.
    let mut found = 0;
    // `target_for`'s arms: `("windows", "aarch64") => "aarch64-pc-windows-msvc",`.
    for line in UPDATE_RS.lines().filter(|l| l.trim_start().starts_with("(\"")) {
        if let Some(rest) = line.split(") => \"").nth(1) {
            let target = rest.split('"').next().unwrap();
            found += 1;
            assert!(
                matrix_targets().iter().any(|m| m == target),
                "src/commands/update.rs requests {target}, which release.yml does not build"
            );
        }
    }
    assert!(found >= OLD_UPDATER_TARGETS.len(), "could not find target_for() in update.rs");
}

#[test]
fn unix_archive_name_format_and_layout_are_stable() {
    let body = step_body("Package binary (Unix)");
    assert!(
        body.contains("cd target/${{ matrix.target }}/release"),
        "Unix packaging must archive from the release dir so files sit at the archive root"
    );
    assert!(
        body.contains("FILES=\"qsmxt\""),
        "the qsmxt binary must be at the archive root (old updaters look for <root>/qsmxt)"
    );
    assert!(
        body.contains("tar czf ../../../qsmxt-${{ github.ref_name }}-${{ matrix.target }}.tar.gz $FILES"),
        "Unix archives must stay gzip tarballs named qsmxt-<tag>-<target>.tar.gz"
    );
}

#[test]
fn windows_archive_name_format_and_layout_are_stable() {
    let body = step_body("Package binary (Windows)");
    assert!(body.contains("cd target/${{ matrix.target }}/release"));
    assert!(
        body.contains("FILES=\"qsmxt.exe\""),
        "qsmxt.exe must be at the archive root (old updaters look for <root>/qsmxt.exe)"
    );
    assert!(
        body.contains("7z a ../../../qsmxt-${{ github.ref_name }}-${{ matrix.target }}.zip $FILES"),
        "Windows archives must stay zip files named qsmxt-<tag>-<target>.zip"
    );
}

#[test]
fn archives_are_uploaded_under_those_names() {
    let body = step_body("Upload release asset");
    for ext in ["tar.gz", "zip"] {
        let name = format!("qsmxt-${{{{ github.ref_name }}}}-${{{{ matrix.target }}}}.{ext}");
        assert!(body.contains(&name), "Upload release asset no longer uploads {name}");
    }
}

#[test]
fn binary_version_is_stamped_from_the_tag() {
    // Old updaters compare CARGO_PKG_VERSION with the latest tag by string equality
    // (after stripping a leading 'v'). An unstamped binary would be offered the same
    // release forever.
    let body = step_body("Set version from release tag");
    assert!(body.contains("VERSION=\"${GITHUB_REF_NAME#v}\""));
    assert!(body.contains("Cargo.toml"));
}

#[test]
fn archive_name_in_updater_matches_release() {
    // The current updater builds the same name; keep both sides in lockstep.
    assert!(
        UPDATE_RS.contains("format!(\"qsmxt-{}-{}.{}\", tag, target, ext)"),
        "src/commands/update.rs archive_name() changed; release.yml and every v9.x \
         updater use qsmxt-<tag>-<target>.<ext>"
    );
}

#[test]
fn windows_builds_are_full_featured_and_link_the_c_runtime_statically() {
    // Windows on ARM: built natively, deep-learning models in, dcm2niix built from source.
    assert!(
        RELEASE_YML.contains("- target: aarch64-pc-windows-msvc\n            os: windows-11-arm\n            dcm2niix_asset: source\n"),
        "the arm64 Windows release is built natively with dcm2niix from source"
    );
    assert!(!RELEASE_YML.contains("--no-default-features"), "every release target has the deep-learning models");
    let windows_build = step_body("Build release binary (Windows, static C runtime)");
    assert!(windows_build.contains("RUSTFLAGS: -C target-feature=+crt-static"), "{windows_build}");
    assert!(step_body("Check the deep-learning models are in (Windows)").contains("deep-learning models: enabled"));
    // A target dcm2niix is built for is not also downloaded.
    assert!(step_body("Bundle dcm2niix (Windows)").contains("matrix.dcm2niix_asset == 'win'"));
}

const RELEASE_WEB_YML: &str = include_str!("../.github/workflows/release-web.yml");
const SHA256SUMS_SH: &str = include_str!("../.github/scripts/sha256sums.sh");

#[test]
fn the_browser_build_never_takes_a_native_archive_name() {
    // release-web.yml's assets sit beside the native archives. Old and current updaters fetch
    // qsmxt-<tag>-<target>.tar.gz|.zip by exact name, so the browser build's names must not be
    // one of those, and its "target" must not be one release.yml builds.
    let web_assets = ["qsmxt-${TAG}-wasm32-wasip1-threads.wasm.gz", "qsmxt-${TAG}-web-dist.tar.gz"];
    for asset in web_assets {
        assert!(RELEASE_WEB_YML.contains(asset), "release-web.yml no longer publishes {asset}");
    }
    for target in matrix_targets() {
        for asset in web_assets {
            for ext in ["tar.gz", "zip"] {
                assert_ne!(asset, format!("qsmxt-${{TAG}}-{target}.{ext}"));
            }
        }
    }
    assert!(!matrix_targets().iter().any(|t| t == "wasm32-wasip1-threads" || t == "web-dist"));
}

#[test]
fn the_browser_build_is_checksummed_with_the_archives() {
    // SHA256SUMS covers the browser build: the release's checksums job waits for it and
    // downloads it, and sha256sums.sh lists *.wasm.gz as well as the archives.
    assert!(RELEASE_YML.contains("needs: [build, web]"));
    assert!(RELEASE_YML.contains("uses: ./.github/workflows/release-web.yml"));
    assert!(RELEASE_YML.contains("-p \"qsmxt-${GITHUB_REF_NAME}-*.wasm.gz\""));
    assert!(SHA256SUMS_SH.contains("qsmxt-*.tar.gz qsmxt-*.zip qsmxt-*.wasm.gz"));
}
