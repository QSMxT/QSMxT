//! `qsmxt web`'s access policies: what the server lets the page do with the files, enforced in the
//! API (endpoints refuse; the page, told the policy in `hello`, hides what is unavailable).
//!
//! What a browser shows can be screen-captured or read from its memory, and a run's outputs come
//! from its inputs: this stops casual and bulk export and records access. It is a policy and
//! audit layer, not data-loss prevention.

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::cli::WebArgs;

/// The shell the page's terminal offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// No shell: the TUI and the page's actions.
    None,
    /// The page's emulated shell: `qsmxt` and its file built-ins, confined to the root.
    Qsmxt,
    /// A real login shell at the root (trusted, personal use).
    Full,
}

#[derive(Debug)]
pub struct Policy {
    pub name: String,
    pub download: bool,
    pub upload: bool,
    pub outputs_only: bool,
    pub quantitative_only: bool,
    pub hide_identifiers: bool,
    pub shell: Shell,
    /// An argon2id hash (PHC string), from QSMXT_WEB_PASSWORD_HASH or --password-file.
    pub password: Option<String>,
    log: Option<Mutex<std::fs::File>>,
}

/// Sidecar fields that identify a person or a session, removed when identifiers are hidden.
const IDENTIFYING: [&str; 14] = [
    "PatientName", "PatientID", "PatientBirthDate", "PatientSex", "PatientAge", "PatientWeight", "PatientSize",
    "AcquisitionDateTime", "AcquisitionDate", "AcquisitionTime", "StudyDate", "SeriesDate", "InstitutionName", "InstitutionAddress",
];

impl Policy {
    /// The policy the flags (and a preset) give.
    pub fn from_args(args: &WebArgs) -> Result<Policy, String> {
        let preset = args.policy.as_deref().unwrap_or("open");
        let mut p = Policy {
            name: preset.to_string(), download: true, upload: true, outputs_only: false, quantitative_only: false,
            hide_identifiers: false, shell: Shell::Qsmxt, password: None, log: None,
        };
        match preset {
            "open" => {}
            "restricted" => {
                p.download = false;
                p.hide_identifiers = true;
            }
            "outputs-only" => {
                p.download = false;
                p.hide_identifiers = true;
                p.outputs_only = true;
            }
            other => return Err(format!("--policy {other}: one of open, restricted, outputs-only")),
        }
        p.download &= !args.no_download;
        p.upload &= !args.no_upload;
        p.outputs_only |= args.outputs_only;
        p.quantitative_only |= args.quantitative_only;
        p.hide_identifiers |= args.hide_identifiers;
        p.shell = match args.shell.as_deref().unwrap_or("qsmxt") {
            "none" => Shell::None,
            "qsmxt" => Shell::Qsmxt,
            "full" => Shell::Full,
            other => return Err(format!("--shell {other}: one of none, qsmxt, full")),
        };
        if p.shell == Shell::Full && preset != "open" {
            return Err(format!("--shell full gives a real shell: the {preset} policy does not allow it"));
        }
        p.password = match (&args.password_file, std::env::var("QSMXT_WEB_PASSWORD_HASH").ok().filter(|h| !h.is_empty())) {
            (Some(file), _) => Some(std::fs::read_to_string(file).map_err(|e| format!("--password-file {}: {e}", file.display()))?.trim().to_string()),
            (None, hash) => hash,
        };
        if let Some(h) = &p.password {
            if argon2::PasswordHash::new(h).is_err() || !h.starts_with("$argon2") {
                return Err("the password hash is not one `qsmxt web --hash-password` makes (argon2)".into());
            }
        }
        if preset != "open" && p.password.is_none() {
            log::warn!("The {preset} policy without a password: anyone with the token gets in (set QSMXT_WEB_PASSWORD_HASH)");
        }
        let root = args.root.clone().unwrap_or_else(|| std::path::PathBuf::from("."));
        let log_path = args.access_log.clone().or_else(|| (preset != "open").then(|| root.join(".qsmxt").join("access.log")));
        if let Some(path) = log_path {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            p.log = Some(Mutex::new(file));
        }
        Ok(p)
    }

    /// What the page is told (`hello`).
    pub fn describe(&self) -> Value {
        json!({
            "name": self.name, "download": self.download, "upload": self.upload, "outputs_only": self.outputs_only,
            "quantitative_only": self.quantitative_only, "hide_identifiers": self.hide_identifiers,
            "shell": match self.shell { Shell::None => "none", Shell::Qsmxt => "qsmxt", Shell::Full => "full" },
            "password": self.password.is_some(),
        })
    }

    /// Whether the page may see `page` (a `/data/…` path) at all.
    pub fn visible(&self, page: &str) -> bool {
        if self.hide_identifiers && (page.ends_with("/participants.tsv") || page.ends_with("/participants.json") || page.contains("/sourcedata/") || page.ends_with("/sourcedata")) {
            return false;
        }
        if self.outputs_only {
            // Folders on the way to derivatives, derivatives, and QSMxT's own files.
            let derived = page.contains("/derivatives/") || page.ends_with("/derivatives") || page.contains("/.qsmxt") || page.starts_with("/tmp");
            let folder_above = !page.contains('.') && page.matches('/').count() <= 2;
            return derived || folder_above;
        }
        true
    }

    /// Whether the page may read `page`'s bytes (`download`: to save them, not to show them).
    pub fn readable(&self, page: &str, download: bool) -> Result<(), &'static str> {
        if !self.visible(page) {
            return Err("this file is not available under the server's policy");
        }
        if download && !self.download {
            return Err("downloads are off on this server");
        }
        let image = [".nii", ".nii.gz", ".mgz", ".mgh", ".nrrd", ".dcm"].iter().any(|x| page.ends_with(x));
        if self.quantitative_only && image {
            return Err("images are not shown on this server (tables only)");
        }
        Ok(())
    }

    /// Whether the page may write `page` (uploads; QSMxT's own files and the page's scratch are
    /// always allowed).
    pub fn writable(&self, page: &str) -> Result<(), &'static str> {
        if self.upload || page.starts_with("/tmp/") || page.contains("/.qsmxt/") {
            Ok(())
        } else {
            Err("uploads are off on this server")
        }
    }

    /// A sidecar as served: without identifying fields when they are hidden.
    pub fn filter(&self, page: &str, bytes: Vec<u8>) -> Vec<u8> {
        if !self.hide_identifiers || !page.ends_with(".json") {
            return bytes;
        }
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(mut o)) => {
                for k in IDENTIFYING {
                    o.remove(k);
                }
                serde_json::to_vec_pretty(&Value::Object(o)).unwrap_or(bytes)
            }
            _ => bytes,
        }
    }

    /// One line of the access log, when there is one.
    pub fn record(&self, who: &str, op: &str, path: &str, detail: &str) {
        let Some(log) = &self.log else { return };
        let line = json!({ "time": chrono_now(), "who": who, "op": op, "path": path, "detail": detail });
        if let Ok(mut f) = log.lock() {
            let _ = writeln!(f, "{line}");
        }
    }

    /// Whether `password` is the one set.
    pub fn password_ok(&self, password: &str) -> bool {
        use argon2::PasswordVerifier;
        let Some(h) = &self.password else { return true };
        argon2::PasswordHash::new(h).is_ok_and(|hash| argon2::Argon2::default().verify_password(password.as_bytes(), &hash).is_ok())
    }
}

fn chrono_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{secs}")
}

/// An argon2id hash of `password` (PHC string), salted with `salt` (random bytes).
pub fn hash_with(salt: &[u8], password: &str) -> Result<String, String> {
    use argon2::PasswordHasher;
    let salt = argon2::password_hash::SaltString::encode_b64(salt).map_err(|e| e.to_string())?;
    argon2::Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| e.to_string())
}

/// `qsmxt web --hash-password`: an argon2id hash of the password read from standard input, for
/// QSMXT_WEB_PASSWORD_HASH or --password-file.
pub fn hash_password(salt: &[u8]) -> std::io::Result<()> {
    let mut password = String::new();
    std::io::stdin().read_line(&mut password)?;
    let hash = hash_with(salt, password.trim_end_matches(['\n', '\r'])).map_err(std::io::Error::other)?;
    println!("{hash}");
    Ok(())
}

/// Whether `path` names a file the access log is in (never served).
pub fn is_log(path: &Path) -> bool {
    path.ends_with(".qsmxt/access.log")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(name: &str) -> Policy {
        use clap::Parser;
        let cli = crate::cli::Cli::parse_from(["qsmxt", "web", "--policy", name, "--access-log", "/dev/null"]);
        let crate::cli::Command::Web(args) = cli.command else { panic!("not web") };
        Policy::from_args(&args).unwrap()
    }

    /// The presets refuse what they say, and the open one nothing.
    #[test]
    fn presets_refuse_what_they_say() {
        let open = policy("open");
        assert!(open.readable("/data/ds/sub-1/anat/x.nii.gz", true).is_ok());
        let restricted = policy("restricted");
        assert!(restricted.readable("/data/ds/sub-1/anat/x.nii.gz", false).is_ok());
        assert!(restricted.readable("/data/ds/sub-1/anat/x.nii.gz", true).is_err(), "no downloads");
        assert!(!restricted.visible("/data/ds/participants.tsv"));
        let outputs = policy("outputs-only");
        assert!(!outputs.visible("/data/ds/sub-1/anat/x.nii.gz"));
        assert!(outputs.visible("/data/ds/derivatives/qsmxt/sub-1/anat/x_Chimap.nii"));
        assert!(outputs.writable("/tmp/plan.toml").is_ok());
    }

    /// Identifying sidecar fields go, the rest stays.
    #[test]
    fn identifiers_are_stripped_from_sidecars() {
        let p = policy("restricted");
        let out = p.filter("/data/ds/x.json", br#"{"PatientName": "A", "EchoTime": 0.01}"#.to_vec());
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert!(v.get("PatientName").is_none());
        assert_eq!(v["EchoTime"], 0.01);
    }

    #[test]
    fn a_password_checks_against_its_hash() {
        let mut p = policy("open");
        p.password = Some(hash_with(b"0123456789abcdef", "secret").unwrap());
        assert!(p.password.as_deref().unwrap().starts_with("$argon2id$"));
        assert!(p.password_ok("secret"));
        assert!(!p.password_ok("guess"));
    }
}
