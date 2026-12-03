//! `qsmxt web`'s paths: the page's (`/data/…`, `/tmp/…`) and the ones here (under `--root`),
//! each way, and the checks that keep what the page names inside the root, symbolic links
//! included.

use std::path::Component;

use super::*;

impl Server {
    /// A page path (`/data/…`, `/tmp/…`) as a path under `--root`, refused when it leads outside
    /// it: `..`, or a symbolic link anywhere on the way (an existing file, or the folders a new one
    /// would be written in).
    pub(super) fn native(&self, page: &str) -> Result<PathBuf, String> {
        let r = self.roots();
        let (base, rest) = match (page.strip_prefix("/data"), page.strip_prefix("/tmp")) {
            (Some(rest), _) if rest.is_empty() || rest.starts_with('/') => (r.root.clone(), rest),
            (_, Some(rest)) if rest.is_empty() || rest.starts_with('/') => (PathBuf::from(&r.tmp_text), rest),
            _ => return Err(format!("{page}: not under /data")),
        };
        let mut out = base;
        for c in Path::new(rest.trim_start_matches('/')).components() {
            match c {
                Component::Normal(x) => out.push(x),
                Component::CurDir => {}
                _ => return Err(format!("{page}: not under /data")),
            }
        }
        if !contained(&r.root, &out) {
            return Err(format!("{page}: outside the folder qsmxt web serves"));
        }
        Ok(out)
    }

    /// A native path as the page's (`<root>/…` → `/data/…`).
    pub(super) fn page_path(&self, native: &str) -> String {
        let r = self.roots();
        if let Some(rest) = native.strip_prefix(&r.tmp_text).filter(|r| r.is_empty() || r.starts_with('/')) {
            return format!("/tmp{rest}");
        }
        match native.strip_prefix(&r.root_text) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("/data{rest}"),
            _ => native.to_string(),
        }
    }

    /// `/data/…` → `<root>/…` in one argument (`--flag=/data/x` too).
    pub(super) fn native_arg(&self, arg: &str) -> String {
        let r = self.roots();
        let swap = |s: &str| -> String {
            if s == "/data" || s.starts_with("/data/") {
                format!("{}{}", r.root_text, &s[5..])
            } else if s == "/tmp" || s.starts_with("/tmp/") {
                format!("{}{}", r.tmp_text, &s[4..])
            } else {
                s.to_string()
            }
        };
        match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => format!("{flag}={}", swap(value)),
            _ => swap(arg),
        }
    }

    /// Every string in `v` passed through `f`.
    pub(super) fn map_strings(v: &mut Value, f: &dyn Fn(&str) -> String) {
        match v {
            Value::String(s) => *s = f(s),
            Value::Array(a) => a.iter_mut().for_each(|x| Self::map_strings(x, f)),
            Value::Object(o) => o.values_mut().for_each(|x| Self::map_strings(x, f)),
            _ => {}
        }
    }

    /// Text as the page sees it: paths under the root (and its /tmp) as /data/… (and /tmp/…).
    /// Only whole names: with the root `/x/data`, `/x/data2` stays as it is.
    pub(super) fn page_text(&self, bytes: Vec<u8>) -> Vec<u8> {
        let r = self.roots();
        match String::from_utf8(bytes) {
            Ok(text) if text.contains(&r.root_text) => {
                replace_path(&replace_path(&text, &r.tmp_text, "/tmp"), &r.root_text, "/data").into_bytes()
            }
            Ok(text) => text.into_bytes(),
            Err(e) => e.into_bytes(),
        }
    }

    pub(super) fn to_page(&self, mut v: Value) -> Value {
        Self::map_strings(&mut v, &|s| self.page_path(s));
        v
    }

    /// JSON lines from the page with their paths as here (`/data/…` → the root); other text as it is.
    pub(super) fn lines_to_native(&self, data: Vec<u8>) -> Vec<u8> {
        let Ok(text) = std::str::from_utf8(&data) else { return data };
        let mut out = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches('\n');
            match serde_json::from_str::<Value>(body) {
                Ok(v) if v.is_object() => {
                    out.push_str(&self.to_native(v).to_string());
                    if line.ends_with('\n') {
                        out.push('\n');
                    }
                }
                _ => out.push_str(line),
            }
        }
        out.into_bytes()
    }

    pub(super) fn to_native(&self, mut v: Value) -> Value {
        Self::map_strings(&mut v, &|s| self.native_arg(s));
        v
    }

    /// A file the page writes, as QSMxT here reads it: in JSON and TOML (a conversion's mapping,
    /// a settings file), string values that are page paths (`/data/…`, `/tmp/…`) become the
    /// paths here. Read back by the page, they are its own again ([`Server::page_text`]). Other
    /// files, and files with no such path, are written as they come.
    pub(super) fn native_file(&self, page: &str, bytes: Vec<u8>) -> Vec<u8> {
        if page.ends_with(".json") {
            let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else { return bytes };
            let before = v.clone();
            Self::map_strings(&mut v, &|s| self.native_arg(s));
            if v == before {
                return bytes;
            }
            let mut out = serde_json::to_vec_pretty(&v).unwrap_or(bytes);
            out.push(b'\n');
            return out;
        }
        if page.ends_with(".toml") {
            let Some(text) = std::str::from_utf8(&bytes).ok() else { return bytes };
            let Ok(mut v) = toml::from_str::<toml::Value>(text) else { return bytes };
            let before = v.clone();
            map_toml(&mut v, &|s| self.native_arg(s));
            if v == before {
                return bytes;
            }
            return toml::to_string(&v).map(String::into_bytes).unwrap_or(bytes);
        }
        bytes
    }
}

fn map_toml(v: &mut toml::Value, f: &dyn Fn(&str) -> String) {
    match v {
        toml::Value::String(s) => *s = f(s),
        toml::Value::Array(a) => a.iter_mut().for_each(|x| map_toml(x, f)),
        toml::Value::Table(t) => t.iter_mut().for_each(|(_, x)| map_toml(x, f)),
        _ => {}
    }
}

/// `text` with `from` (a path) replaced by `to` where it is a whole name: not followed by more of
/// a name (a letter, digit, `_`, `-` or `.`).
fn replace_path(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(from) {
        let after = &rest[i + from.len()..];
        let whole = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.')));
        out.push_str(&rest[..i]);
        out.push_str(if whole { to } else { from });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `path` stays inside `root` (canonical) with every symbolic link on the way followed:
/// the longest part of it that exists (a link counts, even a broken one) is resolved and must be
/// under the root. A broken link is refused: writing through it would create its target.
pub(super) fn contained(root: &Path, path: &Path) -> bool {
    let mut at = path;
    loop {
        if std::fs::symlink_metadata(at).is_ok() {
            return std::fs::canonicalize(at).is_ok_and(|real| real.starts_with(root));
        }
        match at.parent() {
            Some(p) => at = p,
            None => return false,
        }
    }
}

/// What the page is shown of `path` (already under the root): its metadata, and whether it is a
/// symbolic link. A link is shown, as what it points to, only when that is inside the root.
pub(super) fn shown(root: &Path, path: &Path) -> Option<(std::fs::Metadata, bool)> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.file_type().is_symlink() {
        return Some((m, false));
    }
    let real = std::fs::canonicalize(path).ok()?;
    if !real.starts_with(root) {
        return None;
    }
    Some((std::fs::metadata(path).ok()?, true))
}
