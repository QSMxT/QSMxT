//! Where an example acquisition can be downloaded from, and in what order to try.
//!
//! Every acquisition is published as a packed archive on OSF. OSF sends no CORS headers, so a web
//! page cannot read it, and the browser build of QSMxT cannot fetch it. Some acquisitions also
//! have a copy on Hugging Face, which allows cross-origin downloads: the same volumes split into
//! one file per echo (the copy qsmbly and the QSMxT web page load). Natively OSF comes first and
//! the copies are fallbacks; the browser build uses only the copies it can read.
//!
//! The per-echo copy holds exactly the archive's voxel data and affine, so both materialize into
//! the same BIDS tree. Every file is checked against the SHA-256 recorded here.

use super::Example;

/// One file of a per-echo copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MirrorFile {
    pub name: &'static str,
    /// Exact size in bytes.
    pub bytes: u64,
    /// Lowercase hex SHA-256.
    pub sha256: &'static str,
}

/// A copy of one acquisition split into one 3D file per echo, named
/// `<prefix>_echo-<n>_part-<mag|phase>_MEGRE.{nii.gz,json}`.
#[derive(Debug, PartialEq, Eq)]
pub struct EchoMirror {
    /// Who hosts it, for messages.
    pub host: &'static str,
    /// Files are fetched from `<base_url>/<name>`.
    pub base_url: &'static str,
    pub prefix: &'static str,
    pub echoes: usize,
    pub files: &'static [MirrorFile],
    /// The host sends `Access-Control-Allow-Origin` on every hop of the download, so the browser
    /// build can fetch it.
    pub cors: bool,
}

impl EchoMirror {
    /// Total size of all files.
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }

    pub fn url(&self, file: &MirrorFile) -> String {
        format!("{}/{}", self.base_url, file.name)
    }

    /// The name of one echo's file (`echo` counts from 1).
    pub fn file_name(&self, echo: usize, part: &str, ext: &str) -> String {
        format!("{}_echo-{echo}_part-{part}_MEGRE.{ext}", self.prefix)
    }
}

/// `prisma-bridge-run1` on Hugging Face (`qsmxt/qsm-example-data`), pinned to the commit the
/// checksums below were taken from. Its README names the OSF archive it was split from.
const HF_PRISMA_BRIDGE_RUN1: EchoMirror = EchoMirror {
    host: "Hugging Face",
    base_url: "https://huggingface.co/datasets/qsmxt/qsm-example-data/resolve/59ec1f0b58cb230ab701a1348b545fb3d36e12c6",
    prefix: "sub-1",
    echoes: 5,
    cors: true,
    files: &[
        MirrorFile { name: "sub-1_echo-1_part-mag_MEGRE.json", bytes: 438, sha256: "7992c615fd76f35d1580fe9375f428b36515fad425db214347057f3a0453544e" },
        MirrorFile { name: "sub-1_echo-1_part-mag_MEGRE.nii.gz", bytes: 7708032, sha256: "eb1f15f8d5d58fb25aeaa916214d65dde946adf82bd9c0a53a9e2a2e6360599b" },
        MirrorFile { name: "sub-1_echo-1_part-phase_MEGRE.json", bytes: 451, sha256: "272621a1d35e9b6cc02694b1e4092e979b746e7f92d161c7bf3c8191ad0aa7a7" },
        MirrorFile { name: "sub-1_echo-1_part-phase_MEGRE.nii.gz", bytes: 12970005, sha256: "05288ca56021e5edaab311a3dc0677049fdf8c04eb620892cc32ca6c330a8847" },
        MirrorFile { name: "sub-1_echo-2_part-mag_MEGRE.json", bytes: 438, sha256: "8f08e1094d1a37a53ee6545e5c5d52adc328a2ffba4e2998c027fcd44afba95c" },
        MirrorFile { name: "sub-1_echo-2_part-mag_MEGRE.nii.gz", bytes: 7557858, sha256: "f92b3d751dddb5883c422530daa9e9434e4b6cfc46d8ed82bc2aa49617b8412c" },
        MirrorFile { name: "sub-1_echo-2_part-phase_MEGRE.json", bytes: 451, sha256: "17832c1c3c3975520a50f1b362dcfe707299d1f275371f264dde4f6ff911bf8b" },
        MirrorFile { name: "sub-1_echo-2_part-phase_MEGRE.nii.gz", bytes: 13208803, sha256: "0ffb6e2b97feb5264c85eafac8abdf45a2eca07fe2bdaac8c48c0254609d7c95" },
        MirrorFile { name: "sub-1_echo-3_part-mag_MEGRE.json", bytes: 438, sha256: "167a0738693c4fd3ea3e4d033be197ff34f382b7f2c3a8b03fb75938689aeab1" },
        MirrorFile { name: "sub-1_echo-3_part-mag_MEGRE.nii.gz", bytes: 7472120, sha256: "040f0e3c71cf7e9d859f41a7574cf68151c1ecf8ec3b0659fdcd4aed5c3a7a77" },
        MirrorFile { name: "sub-1_echo-3_part-phase_MEGRE.json", bytes: 451, sha256: "595e3a2c6ffa9f08ab117e564a9b25656658c0582c7e5a6ecd6450390dc85c75" },
        MirrorFile { name: "sub-1_echo-3_part-phase_MEGRE.nii.gz", bytes: 13302798, sha256: "015723e15f8cdae5ac04c0940eb3583a4ca263d138c823f9ad43863df5c78662" },
        MirrorFile { name: "sub-1_echo-4_part-mag_MEGRE.json", bytes: 438, sha256: "8ed3f376d820c3d7d1f1e04789f61e9917284b2a8ac9d626db3033bd700690e0" },
        MirrorFile { name: "sub-1_echo-4_part-mag_MEGRE.nii.gz", bytes: 7329516, sha256: "3754b03e846412c6514c71e44b05586c24fa7183e5c6d16067c07d77ffe9bcf4" },
        MirrorFile { name: "sub-1_echo-4_part-phase_MEGRE.json", bytes: 451, sha256: "57eabd85c375924fd6158808189f0406ef8860d0ee905a7344d03ee807f486c7" },
        MirrorFile { name: "sub-1_echo-4_part-phase_MEGRE.nii.gz", bytes: 13380361, sha256: "a4be89cdd2148569914d17efb00c59fa8ed3a243db8602e91be55df1ece6a4cb" },
        MirrorFile { name: "sub-1_echo-5_part-mag_MEGRE.json", bytes: 438, sha256: "a18161cf2adc4e4416af4afd423628e4a336b93a34a5a3e0c2001793956519d8" },
        MirrorFile { name: "sub-1_echo-5_part-mag_MEGRE.nii.gz", bytes: 7123046, sha256: "4e86801dab953da3289efb4466d9008dbd0926bc87be4270d7e11345f67ec65a" },
        MirrorFile { name: "sub-1_echo-5_part-phase_MEGRE.json", bytes: 451, sha256: "c9d9883dd955aa9f7bbb8d273c31500528d7d6cce51fdc34d95ad62b94258b1e" },
        MirrorFile { name: "sub-1_echo-5_part-phase_MEGRE.nii.gz", bytes: 13395739, sha256: "79b612fd6f986fde023e969b3740616c5ca4b3961dbdb8f719bc7d9e4809b670" },
    ],
};

/// The per-echo copies of each acquisition, by registry id, in the order to try them.
const ECHO_MIRRORS: &[(&str, &EchoMirror)] = &[("prisma-bridge-run1", &HF_PRISMA_BRIDGE_RUN1)];

/// The per-echo copies of `example`, in the order to try them.
pub fn echo_mirrors(example: &Example) -> impl Iterator<Item = &'static EchoMirror> + '_ {
    ECHO_MIRRORS.iter().filter(move |(id, _)| *id == example.id).map(|(_, m)| *m)
}

/// One place to download an acquisition from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The archive from the site mirror named by `$QSMXT_EXAMPLE_BASE_URL`.
    Site(String),
    /// The archive on OSF, where the data are published.
    Osf(String),
    /// A per-echo copy.
    Echoes(&'static EchoMirror),
}

impl Source {
    /// Where it is, for messages.
    pub fn describe(&self) -> String {
        match self {
            Source::Site(url) | Source::Osf(url) => url.clone(),
            Source::Echoes(m) => format!("{} ({})", m.host, m.base_url),
        }
    }
}

/// Where to download `example` from, in order.
///
/// A site mirror (`base_url`) replaces every other source: a site that sets one may have no
/// outside network. Otherwise natively OSF comes first and the per-echo copies follow as
/// fallbacks. The browser build (`browser`) skips OSF, which it cannot read, and any copy whose
/// host does not allow cross-origin downloads; the list is then empty for an acquisition with no
/// such copy.
pub fn sources(example: &Example, base_url: Option<&str>, browser: bool) -> Vec<Source> {
    if let Some(base) = base_url {
        return vec![Source::Site(example.site_url(base))];
    }
    let copies = echo_mirrors(example).filter(|m| !browser || m.cors).map(Source::Echoes);
    if browser {
        copies.collect()
    } else {
        std::iter::once(Source::Osf(example.osf_url())).chain(copies).collect()
    }
}

/// [`sources`] for this build and environment.
pub fn sources_here(example: &Example) -> Vec<Source> {
    let base = std::env::var(super::BASE_URL_ENV).ok();
    sources(example, base.as_deref(), cfg!(target_os = "wasi"))
}

/// What the browser build says for an acquisition it has no source for.
pub fn no_browser_source(example: &Example) -> String {
    let can: Vec<&str> = super::EXAMPLES
        .iter()
        .filter(|e| echo_mirrors(e).any(|m| m.cors))
        .map(|e| e.id)
        .collect();
    format!(
        "'{}' is published only on OSF, which does not allow downloads from web pages, so the \
         browser build of QSMxT cannot fetch it. Choose {} instead, load the page's example data \
         with its Get example data button, or upload your own data. On your computer, \
         `qsmxt example --name {}` downloads it.",
        example.id,
        can.join(" or "),
        example.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::example::{find, EXAMPLES};

    #[test]
    fn native_tries_osf_first_then_the_per_echo_copy() {
        let e = find("prisma-bridge-run1").unwrap();
        assert_eq!(
            sources(e, None, false),
            vec![Source::Osf(e.osf_url()), Source::Echoes(&HF_PRISMA_BRIDGE_RUN1)]
        );
        // An acquisition with no copy has OSF alone.
        let other = find("cima-bridge-run1").unwrap();
        assert_eq!(sources(other, None, false), vec![Source::Osf(other.osf_url())]);
    }

    #[test]
    fn the_browser_uses_only_copies_it_can_read() {
        let e = find("prisma-bridge-run1").unwrap();
        assert_eq!(sources(e, None, true), vec![Source::Echoes(&HF_PRISMA_BRIDGE_RUN1)]);
        let other = find("cima-bridge-run1").unwrap();
        assert!(sources(other, None, true).is_empty());
        let msg = no_browser_source(other);
        assert!(msg.contains("cima-bridge-run1") && msg.contains("prisma-bridge-run1"), "{msg}");
        assert!(msg.contains("Get example data"), "{msg}");
    }

    #[test]
    fn a_site_mirror_replaces_every_other_source() {
        let e = find("prisma-bridge-run1").unwrap();
        for browser in [false, true] {
            assert_eq!(
                sources(e, Some("https://mirror.example.org/qsmxt/"), browser),
                vec![Source::Site("https://mirror.example.org/qsmxt/prisma-bridge-run1.zip".into())]
            );
        }
    }

    #[test]
    fn every_per_echo_copy_is_complete_and_names_a_registry_entry() {
        for (id, m) in ECHO_MIRRORS {
            assert!(EXAMPLES.iter().any(|e| e.id == *id), "{id}");
            for echo in 1..=m.echoes {
                for part in ["mag", "phase"] {
                    for ext in ["nii.gz", "json"] {
                        let name = m.file_name(echo, part, ext);
                        assert!(m.files.iter().any(|f| f.name == name), "{id}: {name}");
                    }
                }
            }
            assert_eq!(m.files.len(), m.echoes * 4, "{id}");
            for f in m.files {
                assert_eq!(f.sha256.len(), 64, "{}", f.name);
                assert!(f.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            }
        }
    }
}
