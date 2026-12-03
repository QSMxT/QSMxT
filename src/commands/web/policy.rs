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
    /// The access log's file (resolved), never served, written or removed through the page.
    log_path: Option<std::path::PathBuf>,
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
            hide_identifiers: false, shell: Shell::Qsmxt, password: None, log: None, log_path: None,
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
            p.log_path = std::fs::canonicalize(&path).ok();
        }
        Ok(p)
    }

    /// What the page is told (`hello`).
    /// The `open` preset: nothing restricted.
    pub fn is_open(&self) -> bool {
        self.name == "open"
    }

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

    /// Whether `path` is the access log's file (never served, written or removed through the page).
    pub fn is_log(&self, path: &Path) -> bool {
        path.ends_with(".qsmxt/access.log")
            || self.log_path.as_ref().is_some_and(|log| log.file_name() == path.file_name() && std::fs::canonicalize(path).is_ok_and(|p| p == *log))
    }

    /// One line of the access log, when there is one.
    pub fn record(&self, who: &str, op: &str, path: &str, detail: &str) {
        let Some(log) = &self.log else { return };
        let line = json!({ "time": chrono_now(), "who": who, "op": op, "path": path, "detail": detail });
        if let Ok(mut f) = log.lock() {
            let _ = writeln!(f, "{line}");
        }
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

/// Whether `password` is the one `hash` (argon2, a PHC string) was made from. Slow on purpose:
/// call it off the async workers.
pub fn password_ok(hash: &str, password: &str) -> bool {
    use argon2::PasswordVerifier;
    argon2::PasswordHash::new(hash).is_ok_and(|h| argon2::Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// Refuses access policies the server does not enforce yet. Until every operation (`stat`, both
/// ends of `rename`, the arguments of what it starts, the TUI's messages, the access log's own
/// file, downloads) is checked on the server, a restricted policy would only hide things in the
/// page: so only `open` is accepted (with a password and an access log if wanted).
pub fn refuse_unenforced(args: &WebArgs) -> Result<(), String> {
    let mut asked: Vec<String> = Vec::new();
    if let Some(p) = args.policy.as_deref().filter(|p| *p != "open") {
        asked.push(format!("--policy {p}"));
    }
    for (on, flag) in [
        (args.no_download, "--no-download"), (args.no_upload, "--no-upload"), (args.outputs_only, "--outputs-only"),
        (args.quantitative_only, "--quantitative-only"), (args.hide_identifiers, "--hide-identifiers"),
    ] {
        if on {
            asked.push(flag.to_string());
        }
    }
    if args.shell.as_deref() == Some("none") {
        asked.push("--shell none".into());
    }
    if asked.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{}: restricted access policies are not enforced yet (the server does not yet check them for every operation), \
         so qsmxt web does not start with them. Serve only data everyone with the token may have in full, or keep it \
         off qsmxt web for now",
        asked.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(name: &str) -> Policy {
        let args = WebArgs { policy: Some(name.into()), access_log: Some("/dev/null".into()), ..Default::default() };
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

    /// Every restricting preset and flag is refused at startup (not enforced yet); open, a
    /// password and an access log are not.
    #[test]
    fn restricted_policies_are_refused_until_enforced() {
        let flag = |f: fn(&mut WebArgs)| {
            let mut a = WebArgs::default();
            f(&mut a);
            a
        };
        let refused: [fn(&mut WebArgs); 8] = [
            |a| a.policy = Some("restricted".into()), |a| a.policy = Some("outputs-only".into()), |a| a.no_download = true,
            |a| a.no_upload = true, |a| a.outputs_only = true, |a| a.quantitative_only = true, |a| a.hide_identifiers = true,
            |a| a.shell = Some("none".into()),
        ];
        for (i, f) in refused.into_iter().enumerate() {
            let e = refuse_unenforced(&flag(f)).unwrap_err();
            assert!(e.contains("not enforced yet"), "{i}: {e}");
        }
        let accepted: [fn(&mut WebArgs); 4] = [
            |_| {}, |a| a.policy = Some("open".into()), |a| a.access_log = Some("/dev/null".into()), |a| a.shell = Some("full".into()),
        ];
        for (i, f) in accepted.into_iter().enumerate() {
            assert!(refuse_unenforced(&flag(f)).is_ok(), "{i}");
        }
    }

    #[test]
    fn a_password_checks_against_its_hash() {
        let hash = hash_with(b"0123456789abcdef", "secret").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(password_ok(&hash, "secret"));
        assert!(!password_ok(&hash, "guess"));
    }
}
