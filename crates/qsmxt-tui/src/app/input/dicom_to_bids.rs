//! DICOM to BIDS: the scan and conversion state, and the Series table's keys.

use super::*;
use qsmxt_io::dicom;

// ─── DICOM conversion state ───

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DicomFocus {
    Series(usize), // index into flat series list
    /// A patient's subject label (index into the session's subjects).
    Subject(usize),
    /// Keep the study's DICOM UIDs in the sidecars ([`dicom::convert::ConvertOptions`]).
    KeepUids,
    ConvertButton,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConvertStatus {
    Idle,
    Converting,
    Done,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanStatus {
    Idle,
    Scanning,
    Done,
    Error,
}

pub struct DicomConvertState {
    pub session: Option<qsmxt_engine::dicom::DicomSession>,
    pub convert_status: ConvertStatus,
    pub convert_log: Vec<String>,
    pub convert_errors: Vec<String>,
    pub focus: DicomFocus,
    pub scanned_dir: Option<String>,
    pub scroll_offset: usize,
    pub dicom_dir: String,
    pub output_dir: String,
    /// Convert with `--keep-dicom-uids`.
    pub keep_uids: bool,
    /// The subject label being typed, for the focused patient.
    pub label_editing: bool,
    pub label_text: String,
    pub label_cursor: usize,
    pub scan_status: ScanStatus,
    pub scan_error: Option<String>,
    /// A series' type before `d` left it out, to bring it back (by acquisition and row).
    skipped: std::collections::HashMap<String, qsmxt_engine::dicom::SeriesType>,
    scan_receiver: Option<mpsc::Receiver<Result<qsmxt_engine::dicom::DicomSession, String>>>,
    scan_progress: Arc<AtomicUsize>,
    convert_receiver: Option<mpsc::Receiver<dicom::convert::ConvertMessage>>,
    /// Cached dcm2niix resolution for the availability indicator. `None` until
    /// first checked; the inner `Option` is the resolved path (or `None` if not
    /// found). The convert action re-checks live, so this is display-only.
    dcm2niix_resolved: Option<Option<std::path::PathBuf>>,
}

impl Default for DicomConvertState {
    fn default() -> Self {
        Self {
            session: None,
            convert_status: ConvertStatus::Idle,
            convert_log: Vec::new(),
            convert_errors: Vec::new(),
            focus: DicomFocus::Series(0),
            scanned_dir: None,
            scroll_offset: 0,
            dicom_dir: String::new(),
            output_dir: String::new(),
            keep_uids: false,
            label_editing: false,
            label_text: String::new(),
            label_cursor: 0,
            scan_status: ScanStatus::Idle,
            scan_error: None,
            skipped: Default::default(),
            scan_receiver: None,
            scan_progress: Arc::new(AtomicUsize::new(0)),
            convert_receiver: None,
            dcm2niix_resolved: None,
        }
    }
}

impl DicomConvertState {
    /// The DICOM folders given, separated by `;`, `~` expanded.
    pub fn dirs(&self) -> Vec<std::path::PathBuf> {
        self.dicom_dir.split(';').map(str::trim).filter(|s| !s.is_empty()).map(qsmxt_io::home::expand_tilde).collect()
    }

    /// How many patients (subjects) the scan found.
    fn subject_count(&self) -> usize {
        self.session.as_ref().map_or(0, |s| s.subjects.len())
    }

    /// Where the dataset goes: the output given, else `bids_output` next to the first folder.
    pub fn target(&self) -> std::path::PathBuf {
        let given = self.output_dir.trim();
        if !given.is_empty() {
            return qsmxt_io::home::expand_tilde(given);
        }
        let first = self.dirs().into_iter().next().unwrap_or_default();
        first.parent().unwrap_or(&first).join("bids_output")
    }

    /// Resolve dcm2niix once for the availability indicator, caching the result.
    /// Cheap on repeat calls (no PATH subprocess spawn after the first check).
    pub fn ensure_dcm2niix_checked(&mut self) {
        if self.dcm2niix_resolved.is_none() {
            self.dcm2niix_resolved = Some(dicom::convert::find_dcm2niix());
        }
    }

    /// Cached dcm2niix path for display (`None` if not found or not yet checked).
    pub fn dcm2niix_path(&self) -> Option<&std::path::PathBuf> {
        self.dcm2niix_resolved.as_ref().and_then(|o| o.as_ref())
    }

    /// Kick off a background scan if the directory changed. Non-blocking.
    /// Also polls for completion of any in-progress scan.
    pub fn maybe_rescan(&mut self) {
        // Always poll for background scan completion first
        self.poll_scan();

        let dirs = self.dirs();
        let dir = self.dicom_dir.trim().to_string();
        if dir.is_empty() {
            return;
        }
        // Don't start a new scan if one is already running
        if self.scan_status == ScanStatus::Scanning {
            return;
        }
        // Don't rescan the same directory
        if self.scanned_dir.as_deref() == Some(&dir) {
            return;
        }
        // Only scan when every path is a directory
        if !dirs.iter().all(|d| d.is_dir()) {
            return;
        }

        // Launch background scan
        let (tx, rx) = mpsc::channel();
        self.scan_progress = Arc::new(AtomicUsize::new(0));
        let progress = Arc::clone(&self.scan_progress);
        std::thread::spawn(move || {
            let result = dicom::scan_dicom_directories(&dirs, progress);
            let _ = tx.send(result);
        });

        self.scan_receiver = Some(rx);
        self.scan_status = ScanStatus::Scanning;
        self.scan_error = None;
        self.session = None;
        self.scanned_dir = Some(dir);
    }

    /// Number of files examined so far during a scan.
    pub fn scan_files_examined(&self) -> usize {
        self.scan_progress.load(Ordering::Relaxed)
    }

    /// Poll for background conversion messages. Called each frame.
    pub fn poll_convert(&mut self) -> Option<std::path::PathBuf> {
        let rx = self.convert_receiver.as_ref()?;
        let mut completed_bids_dir = None;
        // Drain all available messages
        loop {
            match rx.try_recv() {
                Ok(dicom::convert::ConvertMessage::Log(line)) => {
                    self.convert_log.push(line);
                }
                Ok(dicom::convert::ConvertMessage::Error(err)) => {
                    self.convert_log.push(format!("ERROR: {}", err));
                    self.convert_errors.push(err);
                }
                Ok(dicom::convert::ConvertMessage::Done { bids_dir }) => {
                    if self.convert_errors.is_empty() {
                        self.convert_status = ConvertStatus::Done;
                    } else {
                        self.convert_status = ConvertStatus::Error;
                    }
                    self.convert_receiver = None;
                    completed_bids_dir = Some(bids_dir);
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.convert_status = ConvertStatus::Error;
                    self.convert_log.push("ERROR: Conversion thread crashed".to_string());
                    self.convert_receiver = None;
                    break;
                }
            }
        }
        completed_bids_dir
    }

    /// Poll for background scan completion. Called each frame.
    pub fn poll_scan(&mut self) {
        let Some(ref rx) = self.scan_receiver else { return };
        match rx.try_recv() {
            Ok(Ok(session)) => {
                self.session = Some(session);
                self.skipped.clear();
                self.focus = DicomFocus::Series(0);
                self.scan_status = ScanStatus::Done;
                self.scan_receiver = None;
            }
            Ok(Err(e)) => {
                self.session = None;
                self.scan_status = ScanStatus::Error;
                self.scan_error = Some(e);
                self.scan_receiver = None;
            }
            Err(mpsc::TryRecvError::Empty) => {
                // Still scanning
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scan_status = ScanStatus::Error;
                self.scan_error = Some("Scan thread crashed".to_string());
                self.scan_receiver = None;
            }
        }
    }

    /// `d` on a series (row `row` of the Series table): leave it out of the conversion, or bring
    /// it back as it was (a reconstruction the scan left out comes back as its kind). Every subject's instance of it goes with it.
    pub fn toggle_skip(&mut self, row: usize) {
        use qsmxt_engine::dicom::SeriesType;
        let Some(session) = self.session.as_mut() else { return };
        let Some(g) = session.unique_series().into_iter().nth(row) else { return };
        let key = format!("{}:{row}", g.acq_name);
        let first = session.series_ref(&g.refs[0]);
        let now = first.series_type;
        // A reconstruction left out at the scan comes back as what it is; a repeated export of
        // the same images would take another series' name, so it comes back in extra_data.
        let back = if first.recon.is_some() { first.auto_type } else { SeriesType::Extra };
        let next = if now == SeriesType::Skip {
            self.skipped.remove(&key).unwrap_or(back)
        } else {
            self.skipped.insert(key, now);
            SeriesType::Skip
        };
        session.set_type_for_refs(&g.refs, next);
    }

    pub fn focus_next(&mut self) {
        // Navigation is over UNIQUE series (one row per series identity), not per-subject instances.
        let series_count = self.session.as_ref().map(|s| s.unique_series_count()).unwrap_or(0);
        match self.focus {
            DicomFocus::Series(i) => {
                if i + 1 < series_count {
                    self.focus = DicomFocus::Series(i + 1);
                } else if self.subject_count() > 0 {
                    self.focus = DicomFocus::Subject(0);
                } else {
                    self.focus = DicomFocus::KeepUids;
                }
            }
            DicomFocus::Subject(i) if i + 1 < self.subject_count() => self.focus = DicomFocus::Subject(i + 1),
            DicomFocus::Subject(_) => self.focus = DicomFocus::KeepUids,
            DicomFocus::KeepUids => self.focus = DicomFocus::ConvertButton,
            DicomFocus::ConvertButton => {}
        }
    }

    pub fn focus_prev(&mut self) {
        match self.focus {
            DicomFocus::Series(0) => {} // at top of series, handle_dicom_tab_key goes to IO
            DicomFocus::Series(i) => self.focus = DicomFocus::Series(i - 1),
            DicomFocus::ConvertButton => self.focus = DicomFocus::KeepUids,
            DicomFocus::KeepUids if self.subject_count() > 0 => self.focus = DicomFocus::Subject(self.subject_count() - 1),
            DicomFocus::Subject(i) if i > 0 => self.focus = DicomFocus::Subject(i - 1),
            DicomFocus::KeepUids | DicomFocus::Subject(_) => {
                let series_count = self.session.as_ref().map(|s| s.unique_series_count()).unwrap_or(0);
                if series_count > 0 {
                    self.focus = DicomFocus::Series(series_count - 1);
                }
            }
        }
    }
}

/// What each DICOM series type means, for the series-type pop-up.
fn series_type_help(t: qsmxt_engine::dicom::SeriesType) -> &'static str {
    use qsmxt_engine::dicom::SeriesType as S;
    match t {
        S::Magnitude => "Gradient-echo magnitude (part-mag)",
        S::Phase => "Gradient-echo phase (part-phase)",
        S::Real => "Real part of a complex gradient-echo image (part-real)",
        S::Imaginary => "Imaginary part of a complex gradient-echo image (part-imag)",
        S::T1w => "T1-weighted structural (T1w)",
        S::Inversion => "An MP2RAGE inversion image (inv-N_MP2RAGE)",
        S::T1map => "The scanner's T1 map (T1map)",
        S::Swi => "The scanner's susceptibility-weighted image (rec-swi_part-mag_T2starw)",
        S::MinIp => "The scanner's minimum-intensity projection (rec-mip_T2starw)",
        S::ScannerQsm => "The scanner's own susceptibility map (rec-scanner_Chimap)",
        S::T2starMap => "The scanner's T2* map (rec-scanner_T2starmap)",
        S::R2starMap => "The scanner's R2* map (rec-scanner_R2starmap)",
        S::Extra => "Kept as dcm2niix writes it, in extra_data/",
        S::Skip => "Not converted",
    }
}

impl App {
    // ─── DICOM Series table key handling ───
    // Handles navigation within the DICOM section (active_field >= INPUT_IO_FIELDS).
    // IO fields (mode selector, directories) are handled by handle_input_tab_key.

    pub(super) fn handle_dicom_tab_key(&mut self, key: KeyEvent) {
        if self.dicom_state.label_editing {
            self.handle_label_editing(key);
            return;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit(),

            // 1..=N, Tab, Shift-Tab: one rule for every tab (see `switch_tab`).
            _ if self.switch_tab(key) => {}

            // Navigation
            KeyCode::Up | KeyCode::Char('k') => {
                if self.dicom_state.focus == DicomFocus::Series(0) {
                    // Go back to IO fields
                    self.active_field = Self::INPUT_IO_FIELDS - 1;
                } else {
                    self.dicom_state.focus_prev();
                }
            }
            KeyCode::Down | KeyCode::Char('j') => self.dicom_state.focus_next(),

            // Interact: a series opens the list of types to give it (and every subject
            // instance that shares its identity).
            KeyCode::Enter | KeyCode::Char(' ') => {
                match self.dicom_state.focus {
                    DicomFocus::Series(_) => self.open_series_type_modal(),
                    DicomFocus::Subject(i) => {
                        let ds = &mut self.dicom_state;
                        let Some(sub) = ds.session.as_ref().and_then(|s| s.subjects.get(i)) else { return };
                        ds.label_text = sub.label().to_string();
                        ds.label_cursor = char_len(&ds.label_text);
                        ds.label_editing = true;
                    }
                    DicomFocus::KeepUids => self.dicom_state.keep_uids = !self.dicom_state.keep_uids,
                    DicomFocus::ConvertButton => {
                        self.run_dicom_conversion();
                    }
                }
            }

            KeyCode::F(5) => self.finish(),

            // Leave the series out, or bring it back (as the Convert task's Series tab).
            KeyCode::Char('d') | KeyCode::Delete => {
                if let DicomFocus::Series(i) = self.dicom_state.focus {
                    self.dicom_state.toggle_skip(i);
                }
            }

            // Every patient's label at once: numbered, or a shared start taken off.
            KeyCode::Char('n') if matches!(self.dicom_state.focus, DicomFocus::Subject(_)) => {
                if let Some(session) = self.dicom_state.session.as_mut() {
                    session.renumber_subjects();
                }
            }
            KeyCode::Char('s') if matches!(self.dicom_state.focus, DicomFocus::Subject(_)) => {
                if let Some(Err(e)) = self.dicom_state.session.as_mut().map(|s| s.strip_subject_prefix()) {
                    self.error_message = Some(e);
                }
            }

            _ => {}
        }
    }

    /// Typing a patient's subject label: Enter gives it (refused, with why, when it cannot be
    /// used), Esc leaves it as it was.
    pub(crate) fn handle_label_editing(&mut self, key: KeyEvent) {
        let ds = &mut self.dicom_state;
        match key.code {
            KeyCode::Esc => ds.label_editing = false,
            KeyCode::Enter => {
                ds.label_editing = false;
                let DicomFocus::Subject(i) = ds.focus else { return };
                let Some(session) = ds.session.as_mut() else { return };
                let Some(patient) = session.subjects.get(i).map(|s| s.patient_id.clone()) else { return };
                if let Err(e) = session.set_subject_label(&patient, Some(&ds.label_text)) {
                    self.error_message = Some(e);
                }
            }
            _ => edit_line(&mut ds.label_text, &mut ds.label_cursor, key),
        }
    }

    /// The focused unique series' type: a pop-up listing every type, the current one highlighted.
    pub(crate) fn open_series_type_modal(&mut self) {
        let DicomFocus::Series(i) = self.dicom_state.focus else { return };
        let Some(session) = self.dicom_state.session.as_ref() else { return };
        let Some(g) = session.unique_series().into_iter().nth(i) else { return };
        let cur = session.series_ref(&g.refs[0]).series_type;
        let all = qsmxt_engine::dicom::SeriesType::ALL;
        self.algo_modal = Some(AlgoModal {
            target: AlgoModalTarget::DicomSeriesType,
            title: "Series type".to_string(),
            options: all.iter().map(|t| t.label().to_string()).collect(),
            help: all.iter().map(|&t| series_type_help(t).to_string()).collect(),
            cursor: all.iter().position(|&t| t == cur).unwrap_or(0),
            offset: Default::default(),
        });
    }

    /// Give the focused unique series a type, and every subject instance sharing its identity.
    pub(crate) fn set_focused_unique_series_type(&mut self, new_type: qsmxt_engine::dicom::SeriesType) {
        let DicomFocus::Series(i) = self.dicom_state.focus else { return };
        let Some(session) = self.dicom_state.session.as_mut() else { return };
        let groups = session.unique_series();
        if let Some(g) = groups.get(i) {
            session.set_type_for_refs(&g.refs, new_type);
        }
    }

    /// Launch the DICOM → BIDS conversion in a background thread.
    pub(crate) fn run_dicom_conversion(&mut self) {
        if self.dicom_state.session.is_none() {
            self.error_message = Some("No DICOM session loaded".to_string());
            return;
        }

        if dicom::convert::find_dcm2niix().is_none() {
            self.error_message = Some(
                "dcm2niix not found (no bundled copy in ~/.qsmxt/bin and not on PATH). \
                 Reinstall qsmxt or install dcm2niix."
                    .to_string(),
            );
            return;
        }

        if self.dicom_state.convert_status == ConvertStatus::Converting {
            return; // already running
        }

        let output_dir = self.dicom_state.target();

        self.dicom_state.convert_status = ConvertStatus::Converting;
        self.dicom_state.convert_log.clear();
        self.dicom_state.convert_errors.clear();
        self.dicom_state.convert_log.push("Starting DICOM to BIDS conversion...".to_string());

        let session = self.dicom_state.session.clone().unwrap();
        let output_path = output_dir;
        let options = dicom::convert::ConvertOptions { keep_dicom_uids: self.dicom_state.keep_uids };
        let (tx, rx) = mpsc::channel();
        self.dicom_state.convert_receiver = Some(rx);

        std::thread::spawn(move || {
            dicom::convert::convert_session_streaming(&session, &output_path, options, &tx);
        });
    }
}
