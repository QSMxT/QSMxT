---
title: Run QSMxT web as a service
description: "Keep qsmxt web running on a server with a systemd user unit, so its page is always there and its runs outlive restarts."
---

**Goal:** keep `qsmxt web` running on a workstation or server, starting with it, so you can
open QSMxT's page there from your browser at any time.

## Steps

1. Pick the folder it serves and a token (any long random string; the page's address carries
   it once, then a cookie does).

2. Write a systemd user unit, `~/.config/systemd/user/qsmxt-web.service`:

   ```ini
   [Unit]
   Description=QSMxT web

   [Service]
   ExecStart=%h/.local/bin/qsmxt web --port 8613 --no-browser --root %h/qsm-data --token YOUR-TOKEN
   Restart=on-failure
   # Stop the server alone: the QSMxT runs it started keep going.
   KillMode=process

   [Install]
   WantedBy=default.target
   ```

3. Start it, and keep it running after you log out:

   ```bash
   systemctl --user daemon-reload
   systemctl --user enable --now qsmxt-web
   loginctl enable-linger "$USER"
   ```

4. Open `http://127.0.0.1:8613/?token=YOUR-TOKEN` there, or from another computer through an
   SSH tunnel (`ssh -L 8613:127.0.0.1:8613 server`).

## Why `KillMode=process`

A `qsmxt run` started from the page runs on its own, apart from the server: its log and
progress go to files under `<root>/.qsmxt/jobs`. When `qsmxt web` stops or restarts (an update,
`systemctl --user restart`), its runs keep going, and the server started again finds them and
shows them on the page as before.

By default, systemd stops everything a service started along with it. `KillMode=process` makes
it stop the server alone, so the runs live on. The TUI and the terminals end with the server
either way. Without the setting, restarting the service stops every run going.

A `qsmxt web` started in a terminal needs nothing: Ctrl-C stops the server, and its runs go on.
