---
title: Use QSMxT in your browser
description: "qsmxt web: QSMxT's page in a browser, with QSMxT running on your computer or a server: datasets, runs, results, the TUI and a terminal."
---

**Goal:** work with QSMxT from a web page: open datasets, convert DICOM or NIfTI to BIDS, run
pipelines and look at the results, with QSMxT itself running natively on your computer or on a
server you reach over SSH.

## Steps

1. Start `qsmxt web` in the folder that holds your data:

   ```sh
   cd ~/qsm-data
   qsmxt web
   ```

   It prints an address with a token, `http://127.0.0.1:8080/?token=…`, and opens it in your
   browser (`--no-browser` to only print it). The token goes into a cookie on the first visit,
   so later visits need only the address.

2. On the page, **Welcome** lists the datasets in the folder. Open one to see its runs, inputs and
   reconstructions. **Run…** (a button, or right-click runs or results) chooses what to run on
   them: QSMxT's defaults, a saved or toolbox pipeline, or a building block such as segmentation
   or SWI. The results appear in the dataset's tab as each run finishes. **Create BIDS dataset…** converts DICOM or NIfTI
   images, through the same steps as `qsmxt dicom-convert --tui` and `qsmxt nifti-convert --tui`.
   **Open in TUI** opens the [TUI](/QSMxT/background/tui/) for the dataset, and the Terminal runs
   `qsmxt` commands in the folder.

3. Stop the server with Ctrl-C. Runs it started keep going, and a `qsmxt web` started again in
   the same folder shows them.

## The folder it works in

The page sees one folder, `--root` (the last one used, else the current directory), shown on
the page as `/data`. Runs write their results there, as `qsmxt run` does. The page can move to
another folder under `--browse`: by default only folders under `--root`. `--browse home` lets it
move anywhere in your home folder, `--browse DIR` anywhere under `DIR`, and `--browse none` keeps
it in `--root`.

## On a server

`qsmxt web` listens on 127.0.0.1 only. On a server or cluster node, start it there and reach it
through an SSH tunnel:

```sh
ssh -L 8080:127.0.0.1:8080 server
```

then open the printed address on your own computer. To keep it running, see
[Run QSMxT web as a service](/QSMxT/how-to/web/). Give a fixed token with `--token-file` (or
`QSMXT_WEB_TOKEN`) rather than `--token`, which every user of the computer can read in the
process list.

## Who can do what

Anyone with the token can do on the page what you can do in a terminal as yourself: read and
change files under `--root` (or `--browse`, when you widen it), run QSMxT, and, with `--shell full`, use a login shell. Keep the
token private, and add a password (`qsmxt web --hash-password`, then `--password-file`) on a
shared computer. The restricting policies (`--policy restricted`, `--policy outputs-only`,
`--no-download` and the like) are refused for now.

`qsmxt web` runs on Linux and macOS. On Windows, run it on a Linux or macOS machine and open the
page through an SSH tunnel.

## Without installing QSMxT

The same page also runs QSMxT built for WebAssembly, entirely in your browser, as
[QSMbly](https://astewartau.github.io/qsmbly/): your files stay on your computer, and runs are limited
by the browser's memory (4 GB) and speed.
