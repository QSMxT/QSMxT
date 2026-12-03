---
title: Run QSMxT web as a service
description: "Keep qsmxt web running on a server with a systemd user unit, so its page is always there and its runs outlive restarts."
---

**Goal:** keep `qsmxt web` running on a workstation or server, starting with it, so you can
open QSMxT's page there from your browser at any time.

## Steps

1. Pick the folder it serves, and make a token (a long random string; the page's address
   carries it once, then a cookie does) in a file only you can read:

   ```bash
   mkdir -p ~/.config/qsmxt
   (umask 077; openssl rand -hex 24 > ~/.config/qsmxt/web.token)
   ```

   Give it as a file (or in `QSMXT_WEB_TOKEN`), not with `--token`: every user of the computer
   can read a command line in the process list, and on a shared server or cluster node they can
   also reach its 127.0.0.1.

2. Write a systemd user unit, `~/.config/systemd/user/qsmxt-web.service`:

   ```ini
   [Unit]
   Description=QSMxT web

   [Service]
   ExecStart=%h/.local/bin/qsmxt web --port 8613 --no-browser --root %h/qsm-data --token-file %h/.config/qsmxt/web.token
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

4. Open `http://127.0.0.1:8613/?token=` followed by the token (`cat ~/.config/qsmxt/web.token`)
   there, or from another computer through an SSH tunnel (`ssh -L 8613:127.0.0.1:8613 server`).

## Why `KillMode=process`

A `qsmxt run` started from the page runs on its own, apart from the server: its log and
progress go to files under `<root>/.qsmxt/jobs`. When `qsmxt web` stops or restarts (an update,
`systemctl --user restart`), its runs keep going, and the server started again finds them and
shows them on the page as before.

By default, systemd stops everything a service started along with it. `KillMode=process` makes
it stop the server alone, so the runs live on. The TUI and the terminals end with the server
either way. Without the setting, restarting the service stops every run going.

A `qsmxt web` started in a terminal needs nothing: Ctrl-C stops the server, and its runs go on.

## Who can get in

Anyone with the token, and with the password too if you set one (`qsmxt web --hash-password`,
then `--password-file` or `QSMXT_WEB_PASSWORD_HASH`): the token opens the sign-in page, the
password the rest. Restricted access policies (`--policy restricted`, `--no-download` and the
like) are not accepted yet: the server does not yet enforce them for everything the page can do,
so `qsmxt web` refuses to start with them. Serve only files everyone with the token may have.

`qsmxt web` runs on Linux and macOS. On Windows, run it on a Linux or macOS machine and open its
page through an SSH tunnel.
