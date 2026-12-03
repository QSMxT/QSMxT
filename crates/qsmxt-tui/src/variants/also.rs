//! The Variants tab's "Also run" list: every pipeline that can run as a variant of its own, in
//! three groups (QSMxT's defaults, the custom pipelines, the toolbox pipelines), each ticked or
//! not. A pipeline is kept and passed by its id (a built-in's, or a custom pipeline's slug), never
//! by the name shown: a display name's slug is not always the id ("STI Suite · STAR-QSM" is
//! `sti-suite-star`). One the data cannot run is dimmed with the reason.

use std::collections::HashSet;

use qsmxt_engine::pipelines;
use qsmxt_engine::scan::ScanFacts;
use qsmxt_engine::sweep;
use qsmxt_engine::PipelineConfig;
use qsmxt_io::library::Place;

use super::VariantsState;
use crate::app::App;

/// The group a pipeline is listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Defaults,
    Custom,
    Toolbox,
}

impl Group {
    pub fn heading(self) -> &'static str {
        match self {
            Group::Defaults => "Defaults",
            Group::Custom => "Custom pipelines",
            Group::Toolbox => "Toolbox pipelines",
        }
    }
}

/// A pipeline the list offers.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    /// What the sweep file, the variant's name and the command line name it by.
    pub id: String,
    /// What the tab shows.
    pub name: String,
    pub group: Group,
    /// Where a custom pipeline is kept ("this dataset"), shown beside it.
    pub place: Option<&'static str>,
    /// Why the data or this build cannot run it.
    pub unavailable: Option<String>,
}

/// The first reason the scan with `facts` cannot run `config`, on one line.
fn refused(facts: &ScanFacts, config: &PipelineConfig) -> Option<String> {
    qsmxt_engine::requirements::scan_check(facts, config).errors.first().map(|e| e.replace('\n', " "))
}

/// The id a pipeline named in an older session or by hand is kept as: a built-in's id for its
/// id or display name, a custom pipeline's slug for its name; a file as it is.
pub fn normalised_id(name: &str) -> String {
    if let Some(id) = pipelines::id_of(name) {
        return id.to_string();
    }
    let file = name.ends_with(".toml") || name.contains('/') || name.contains(std::path::MAIN_SEPARATOR);
    if file { name.to_string() } else { qsmxt_engine::saved_pipeline::slug(name).unwrap_or_else(|_| name.to_string()) }
}

impl VariantsState {
    /// The pipelines also run, each by its id, as an older session may have named them by name.
    pub fn normalise(&mut self) {
        for p in &mut self.also_run {
            *p = normalised_id(p);
        }
        let mut seen = HashSet::new();
        self.also_run.retain(|p| seen.insert(p.clone()));
    }
}

impl App {
    /// Every pipeline the list offers, on `base`: QSMxT's defaults, the custom pipelines (the
    /// dataset's copy first, as `qsmxt run` finds them), any other one already ticked (a file),
    /// then the toolbox pipelines.
    pub(crate) fn also_candidates(&self, base: &PipelineConfig, facts_of: &dyn Fn(&PipelineConfig) -> ScanFacts) -> Vec<Candidate> {
        let builtin = |p: &pipelines::Pipeline| {
            let unavailable = match pipelines::unavailable(base, p.id) {
                Some(why) => Some(why.to_string()),
                None => match sweep::builtin_only(base, p.id) {
                    Ok(c) => refused(&facts_of(&c), &c),
                    Err(e) => Some(e),
                },
            };
            let group = if p.is_toolbox() { Group::Toolbox } else { Group::Defaults };
            Candidate { id: p.id.to_string(), name: p.name.to_string(), group, place: None, unavailable }
        };
        let all = pipelines::pipelines();
        let mut out: Vec<Candidate> = all.iter().filter(|p| !p.is_toolbox()).map(builtin).collect();
        let mut seen: HashSet<String> = HashSet::new();
        for s in &self.pipelines.library.saved {
            if !seen.insert(s.slug.clone()) {
                continue;
            }
            let place = match s.place {
                Place::Dataset => Some("this dataset"),
                Place::Library => None,
                Place::File => Some("file"),
            };
            out.push(Candidate {
                id: s.slug.clone(), name: s.name().to_string(), group: Group::Custom, place,
                unavailable: refused(&facts_of(&s.config), &s.config),
            });
        }
        for id in &self.variants.also_run {
            if out.iter().any(|c| c.id == *id) || pipelines::pipeline(id).is_some() {
                continue;
            }
            let unavailable = match super::lookup(&self.form.bids_dir)(base, id) {
                Ok(c) => refused(&facts_of(&c), &c),
                Err(e) => Some(e),
            };
            out.push(Candidate { id: id.clone(), name: id.clone(), group: Group::Custom, place: None, unavailable });
        }
        out.extend(all.iter().filter(|p| p.is_toolbox()).map(builtin));
        out
    }

    /// Tick or untick pipeline `id` of the list: one the data cannot run is not ticked, and says
    /// why. The pipelines ticked stay in the list's order.
    pub(crate) fn toggle_also(&mut self, id: &str) {
        let listing = self.variant_listing();
        let Some(c) = listing.candidates.iter().find(|c| c.id == id) else { return };
        let st = &mut self.variants;
        if let Some(i) = st.also_run.iter().position(|p| p == id) {
            st.also_run.remove(i);
            self.status_message = Some(format!("{} is no longer run", c.name));
        } else if let Some(why) = &c.unavailable {
            self.status_message = Some(format!("{} cannot run: {why}", c.name));
            return;
        } else {
            st.also_run.push(id.to_string());
            let order = |p: &String| listing.candidates.iter().position(|c| c.id == *p).unwrap_or(usize::MAX);
            st.also_run.sort_by_key(order);
            self.status_message = Some(format!("{} runs as a variant too", c.name));
        }
        self.variants.confirmed = false;
    }
}
