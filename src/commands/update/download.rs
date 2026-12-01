//! Downloading a release archive and checking it against the release's `SHA256SUMS`.

use super::USER_AGENT;
use qsmxt_io::error::QsmxtError;
use std::io::{Read, Write};

/// Read granularity while streaming a release archive.
const CHUNK: usize = 256 * 1024;

/// Streams `url` into `dest`, reporting `(downloaded, total)` as bytes arrive.
///
/// Mirrors the example-dataset downloader: `total` is 0 when the server sends no
/// Content-Length, which callers render as an unbounded spinner rather than a bar.
pub(super) fn download_to(
    url: &str,
    dest: &std::path::Path,
    on_progress: &mut dyn FnMut(u64, u64),
) -> qsmxt_io::Result<()> {
    let response = ureq::get(url)
        .set("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| QsmxtError::Update(format!("Failed to download {}: {}", url, e)))?;

    let total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    let mut file = fs_err::File::create(dest).map_err(|e| {
        QsmxtError::Update(format!("Failed to create {}: {}", dest.display(), e))
    })?;
    let mut reader = response.into_reader();
    let mut buf = vec![0u8; CHUNK];
    let mut downloaded = 0u64;

    on_progress(0, total);
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            QsmxtError::Update(format!("Download interrupted after {} bytes: {}", downloaded, e))
        })?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| {
            QsmxtError::Update(format!("Failed writing {}: {}", dest.display(), e))
        })?;
        downloaded += n as u64;
        on_progress(downloaded, total);
    }
    file.sync_all().map_err(|e| {
        QsmxtError::Update(format!("Failed writing {}: {}", dest.display(), e))
    })?;

    // A short body means the connection dropped cleanly mid-transfer. ureq normally
    // catches that while reading, so this is a backstop for a response whose length we
    // learn only at the end; either way it beats unpacking a truncated archive over
    // the running binary.
    if total > 0 && downloaded != total {
        return Err(QsmxtError::Update(format!(
            "Incomplete download: expected {} bytes, received {}",
            total, downloaded
        )));
    }
    Ok(())
}

pub use qsmxt_io::release::versions::CHECKSUMS_ASSET;

/// Looks up `asset` in a `SHA256SUMS` manifest and returns its lowercase hex digest.
///
/// Accepts the `sha256sum` text (`<hex>  <name>`) and binary (`<hex> *<name>`) forms and
/// ignores blank lines. A malformed line is an error rather than something to skip: a
/// manifest we cannot read is not one we can trust. So is an asset listed twice with
/// different digests.
pub fn expected_sha256(manifest: &str, asset: &str) -> qsmxt_io::Result<String> {
    let mut found: Option<String> = None;
    for (i, line) in manifest.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let malformed = || {
            QsmxtError::Update(format!(
                "{} line {} is malformed (expected '<sha256>  <file>'): {:?}",
                CHECKSUMS_ASSET,
                i + 1,
                line
            ))
        };
        let (hex, rest) = line.split_once(' ').ok_or_else(malformed)?;
        let name = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('*')).ok_or_else(malformed)?;
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) || name.is_empty() {
            return Err(malformed());
        }
        if name == asset {
            let hex = hex.to_ascii_lowercase();
            if let Some(prev) = &found {
                if *prev != hex {
                    return Err(QsmxtError::Update(format!(
                        "{} lists {} twice with different checksums; refusing to install",
                        CHECKSUMS_ASSET, asset
                    )));
                }
            }
            found = Some(hex);
        }
    }
    found.ok_or_else(|| {
        QsmxtError::Update(format!(
            "{} for this release has no entry for {}; refusing to install an unverified binary",
            CHECKSUMS_ASSET, asset
        ))
    })
}

/// Fetches the release's `SHA256SUMS` manifest as text.
fn fetch_checksums(url: &str) -> qsmxt_io::Result<String> {
    let response = ureq::get(url).set("User-Agent", USER_AGENT).call().map_err(|e| {
        QsmxtError::Update(format!(
            "Could not download {} ({}): {}. Refusing to install an unverified binary",
            CHECKSUMS_ASSET, url, e
        ))
    })?;
    // The manifest is a few hundred bytes; cap the read so a hostile server can't make
    // us buffer an unbounded body.
    let mut text = String::new();
    response
        .into_reader()
        .take(1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|e| QsmxtError::Update(format!("Failed to read {}: {}", CHECKSUMS_ASSET, e)))?;
    Ok(text)
}

/// Downloads `asset` from `base` into `dest` and verifies it against the release's
/// `SHA256SUMS` before returning.
///
/// The manifest is fetched first, so a release without one (or without an entry for this
/// archive) is refused before the archive is downloaded at all. On a checksum mismatch the
/// archive is deleted and an error returned; nothing has been extracted at that point.
pub(super) fn download_verified(
    base: &str,
    asset: &str,
    dest: &std::path::Path,
    on_progress: &mut dyn FnMut(u64, u64),
) -> qsmxt_io::Result<()> {
    let manifest = fetch_checksums(&format!("{}/{}", base, CHECKSUMS_ASSET))?;
    let expected = expected_sha256(&manifest, asset)?;

    download_to(&format!("{}/{}", base, asset), dest, on_progress)?;

    let actual = qsmxt_io::example::download::sha256_file(dest).map_err(|e| {
        QsmxtError::Update(format!("Failed to checksum {}: {}", dest.display(), e))
    })?;
    if actual != expected {
        let _ = fs_err::remove_file(dest);
        return Err(QsmxtError::Update(format!(
            "Checksum mismatch for {}: {} says {}, the download is {}. \
             The archive was discarded and nothing was installed",
            asset, CHECKSUMS_ASSET, expected, actual
        )));
    }
    Ok(())
}
