//! [`DataPath`]: the one path type on the wire.

use serde::{Deserialize, Serialize};

/// A path inside the served root: `/`-separated, relative, with no `.` or `..` segment, no empty
/// segment, and no `\` or NUL. `""` is the root itself. The page shows it as `/data/<path>`.
///
/// Made only through [`DataPath::new`] (deserialising one checks it the same way), so a value of
/// this type never leads outside the root by its text; symbolic links are the resolver's to
/// check (`qsmxt web`'s guard).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(transparent)]
pub struct DataPath(String);

impl DataPath {
    /// `text` as a data path, or why it is not one.
    pub fn new(text: &str) -> Result<DataPath, String> {
        if text.is_empty() {
            return Ok(DataPath(String::new()));
        }
        if text.contains('\\') || text.contains('\0') {
            return Err(format!("{text:?}: not a data path (\\ or NUL)"));
        }
        if text.starts_with('/') {
            return Err(format!("{text:?}: not a data path (absolute; give it relative to the root)"));
        }
        for segment in text.split('/') {
            match segment {
                "" => return Err(format!("{text:?}: not a data path (an empty segment)")),
                "." | ".." => return Err(format!("{text:?}: not a data path (a {segment} segment)")),
                _ => {}
            }
        }
        Ok(DataPath(text.to_string()))
    }

    /// The root itself.
    pub fn root() -> DataPath {
        DataPath(String::new())
    }

    /// From the page's display form (`/data/…`, or `/data` for the root), or a data path already.
    pub fn from_page(text: &str) -> Result<DataPath, String> {
        match text.strip_prefix("/data") {
            Some("") => Ok(DataPath::root()),
            Some(rest) if rest.starts_with('/') => DataPath::new(rest.trim_start_matches('/').trim_end_matches('/')),
            _ => DataPath::new(text),
        }
    }

    /// As the page shows it: `/data/<path>`.
    pub fn to_page(&self) -> String {
        if self.0.is_empty() { "/data".into() } else { format!("/data/{}", self.0) }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Its segments, in order.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|s| !s.is_empty())
    }

    /// `self/<rest>`, `rest` being relative segments (checked as a data path).
    pub fn join(&self, rest: &str) -> Result<DataPath, String> {
        let rest = DataPath::new(rest)?;
        Ok(match (self.is_root(), rest.is_root()) {
            (true, _) => rest,
            (_, true) => self.clone(),
            _ => DataPath(format!("{}/{}", self.0, rest.0)),
        })
    }

    /// The folder it is in (the root's is the root).
    pub fn parent(&self) -> DataPath {
        DataPath(self.0.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string()))
    }

    /// Its last segment (`""` for the root).
    pub fn name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or("")
    }

    /// `path` (a native path's text) as a data path under `root` (its text), if it is under it.
    pub fn under(root: &str, path: &str) -> Option<DataPath> {
        let root = root.trim_end_matches('/');
        let rest = path.strip_prefix(root)?;
        if rest.is_empty() {
            return Some(DataPath::root());
        }
        let rest = rest.strip_prefix('/')?;
        DataPath::new(rest.trim_end_matches('/')).ok()
    }
}

impl std::fmt::Display for DataPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DataPath {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        DataPath::new(&text).map_err(serde::de::Error::custom)
    }
}
