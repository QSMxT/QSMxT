---
title: Convert DICOM to BIDS
description: "Turn a folder of DICOMs into a BIDS dataset QSMxT can run on."
---

**Goal:** turn the DICOMs from your scanner into a [BIDS](https://bids.neuroimaging.io/)
dataset, which is what QSMxT runs on. This is the same for every scanner.

## Steps

1. Preview how QSMxT will name each series. Nothing is written yet:

   ```sh
   qsmxt dicom-convert /path/to/dicoms study/bids --dry-run
   ```

   Each line is one series and the name it will get, for example:

   ```
   acq-SWI3mm   SWI_3mm   [Magnitude, for QSM] 2×TEs=[9.4…19.7]ms -> sub-01_acq-SWI3mm_echo-<N>_part-mag_MEGRE
   acq-SWI3mm   SWI_3mm   [Phase, for QSM]     2×TEs=[9.4…19.7]ms -> sub-01_acq-SWI3mm_echo-<N>_part-phase_MEGRE
   acq-t1scout  t1_scout  [Extra] TE=2.0ms -> extra_data/1_t1scout
   ```

   Your gradient-echo scan should appear as `part-mag` and `part-phase` images (`MEGRE` for
   several echoes, `T2starw` for one), marked **for QSM**: those are what `qsmxt run`
   reconstructs QSM from. A series that is converted but not marked (a magnitude with no phase,
   a structural) is not used for QSM. Anything else goes to `extra_data/`. A scan reconstructed
   more than once is converted once ([below](#several-reconstructions-of-one-scan)). Warnings
   after the list point out incomplete exports.

2. Convert:

   ```sh
   qsmxt dicom-convert /path/to/dicoms study/bids
   ```

3. Check that QSMxT finds your scans:

   ```sh
   qsmxt validate study/bids
   ```

## Check and change it in the TUI

To check the classification and change it before converting:

```sh
qsmxt dicom-convert --tui /path/to/dicoms
qsmxt dicom-convert --tui /path/to/dicoms study/bids
```

The TUI opens on three tabs:

- **Source**: the folder, and what QSMxT found there (patients, studies, series).
- **Series**: one row per series, as `--dry-run --json` classifies it: its role (Magnitude,
  Phase, Real, Imaginary, T1w, …), a ✓ in the QSM column for the series `qsmxt run`
  reconstructs QSM from, echoes, echo times, field strength and BIDS name, with any warning
  under it. `Enter` changes a series' role; `d` leaves it out of the conversion (or
  brings it back).
- **Subjects & output**: the subject label each patient's scans get (as `--subject`; `n`
  numbers them 01, 02, …), the output directory (if not given: `bids_output` next to the DICOM
  folder) and *Keep DICOM UIDs*.

**F5 is Convert and exit.** The conversion's progress is on Subjects & output. Once it is done,
choose **Open in the QSMxT TUI** to go on with the new dataset, or **Quit**. `q` quits without
converting. The command exits with status 0 once converted, 3 when you quit without converting,
and 1 on an error. `--subject`, `--subject-map` and `--keep-dicom-uids` work with `--tui` too, as
starting values.

In the full TUI (`qsmxt tui`), choose **Input mode → DICOM -> BIDS** instead: the same Series
table (`Enter` changes a role, `d` leaves a series out) and subjects, under the DICOM directory
and output fields, and **Convert to BIDS**. Give several DICOM folders separated by `;`.

## Several reconstructions of one scan

A scanner can reconstruct one acquisition more than once, for example plainly and with
denoising, and export each as its own series. When nothing QSMxT names series by (image type,
description) tells them apart, QSMxT compares their headers and says which ones differ. Only the
first reconstruction, the one with the lowest series number, is converted, so `qsmxt run` does
not process the same scan twice. The others are listed, not converted, with what differs:

```
acq-MGE  MGE  [Phase, for QSM] 6×TEs=[4.0…29.0]ms (uncombined, 2 coils) -> sub-01_acq-MGE_coil-<NN>_echo-<N>_part-phase_MEGRE (converted; series 60008 is another reconstruction of this acquisition, differing in Image Comments)
acq-MGE  MGE  [Skip] 6×TEs=[4.0…29.0]ms (uncombined, 2 coils) -> not converted (another reconstruction of series 60004 'MGE', left out unless chosen; differs in Image Comments: Denoising {"level":100,…)
```

`--json` gives each such series a `reconstruction` entry: which one it is (`index`), of how many
(`count`), the first one's series number, and the headers that differ (`differs`, each a
`field` and the value). The headers compared are the ones that can describe a reconstruction:
UIDs, dates and times, series and instance numbers, sizes, pixel value ranges and scaling are
left out. If no header differs, the note says only the pixel values do.

To convert another reconstruction, open the Series table (`--tui`) and press `d` on its row. It
is named with a number, `rec-2`, `rec-3`, … in series-number order (`rec-uncombined2` next to
`rec-uncombined`), whichever ones are converted, and `qsmxt run` processes each reconstruction
converted as a run of its own. Press `d` on the first one to leave it out instead.

## Check it worked

`qsmxt validate` lists every run it found, with its echo times and field strength, and says
`QSM reconstruction: yes`. If a scan you expected is missing, it was probably classified as
something else: look for it in `sub-*/extra_data/`.

## If your data is different

Most data converts with no changes. These pages say what QSMxT does for particular data:

- [GE and real/imaginary data](/QSMxT/data/ge-real-imaginary/)
- [Uncombined coil data](/QSMxT/data/uncombined-coils/)
- [Rodent and other non-human data](/QSMxT/data/non-human/), including Bruker ParaVision
  exports: give `dicom-convert` the whole study's DICOM; it finds the multi-echo gradient echo
  among the other scans.
- [Source separation and MESE](/QSMxT/data/source-separation/): the conversion does not name a
  spin-echo scan for you.
- [NIfTI files, not DICOM](/QSMxT/data/non-bids/)

Every series type the conversion recognises is in
[How QSMxT reads your data](/QSMxT/background/input-handling/#what-it-handles), and the name each
gets in [Input data layout](/QSMxT/reference/inputs/#what-qsmxt-dicom-convert-writes).

## Scanning a folder again

Every scan of a DICOM folder (`dicom-convert`, the TUI's Convert and Input tabs, and the web
page) reads each file's header. QSMxT remembers what it found, so the next scan of the same
folder reads only the files that are new or have changed (by size and modification time) and
takes a moment even for thousands of files.

What it remembers is kept in your cache folder, in `qsmxt/dicom-scan` (`~/.cache/qsmxt/dicom-scan`
on Linux and macOS, `%LOCALAPPDATA%\qsmxt\dicom-scan` on Windows, or under `$XDG_CACHE_HOME`),
never in the DICOM folder. It includes the header fields the conversion uses, such as patient
IDs, series descriptions and UIDs. Deleting the folder is always safe. To read every file again,
add `--no-scan-cache`; to never keep it, set the `QSMXT_NO_SCAN_CACHE` environment variable:

```sh
qsmxt dicom-convert /path/to/dicoms study/bids --no-scan-cache
```

## Keeping the study's DICOM UIDs

By default the conversion removes everything that identifies the patient or the study. If you
will send results back to a PACS, add `--keep-dicom-uids`. It keeps the study's UIDs and dates,
still without the patient's name, ID or birth date, so a later
[DICOM export](/QSMxT/how-to/export-dicom/) files its series into the original study:

```sh
qsmxt dicom-convert /data/dicoms study/bids --keep-dicom-uids
```

In the TUI, tick *Keep DICOM UIDs* above *Convert to BIDS*.

:::caution[Not for sharing]
The UIDs name no one, but anyone holding the original study can link such a
dataset back to it, and through it to the patient. Keep a dataset converted with
`--keep-dicom-uids` inside your site; convert again without it to share.
:::

**Next:** [Run QSMxT on your data](/QSMxT/how-to/run-qsm/).
