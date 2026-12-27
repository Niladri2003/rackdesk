# Roadmap

RackDesk is one small program you install on a Linux server. You open it in a browser and get a desktop: windows, a taskbar, an app launcher and apps. The first apps are a file browser and a terminal. It starts light (it runs on a 512 MB VPS), and the app store later adapts to what the server can handle.

How users reach the port is their choice (LAN, their own reverse proxy, SSH forward, VPN or a tunnel). RackDesk doesn't depend on any of these.

## Product goals
Every feature is checked against these 5 goals. A feature that helps none of them is not built.
1. **Useful in the first 5 minutes.** Install with 1 command, sign in, and see the state of the server.
2. **Replaces SSH for daily work.** Files, commands, services, logs and containers are all in the desktop.
3. **Safe to expose.** The security controls are on by default.
4. **Light.** It runs on a 512 MB VPS and does no work while no window is open.
5. **Open source.** The code, the build and the roadmap are public. Anyone can build it, run it, read it and add to it.

## Versions at a glance
| Version | What ships | Extra resources |
|---|---|---|
| **v1** | Desktop shell, sign-in, file browser, terminal, one search across all of them | ~10-30 MB RAM |
| v1.5 | Services, Logs, two-step sign-in, System monitor, a home screen that shows what needs attention | ~0 (data is read only while a window is open) |
| v2 | Containers, scheduled jobs, updates, terminal apps (`btop`, `lazygit`…), local web UIs proxied into windows | ~0 (programs start when opened) |
| v3 | Adaptive app store: detect CPU/RAM/GPU/Docker, show only apps that fit, install web apps | Per app |
| v4 | Stock GUI apps (Flatpak/apt) streamed into windows. Xpra prototype first, then our own headless Wayland compositor (Smithay) with WebRTC and GPU encoding | Per app, on demand |
| Later | Multiple users and roles, several servers in one desktop, sandboxed apps (reusing `~/projects/sandbox`) | - |

## v1 milestones
Each milestone ends with tests passing and the docs updated.

### M0: Skeleton ✅
- Rust workspace (`rd-api`, `rd-fs`, `rd-auth`, `rackdeskd`) and React + TypeScript + Vite in `web/`.
- Rust types are exported to TypeScript with ts-rs.
- **Random initial admin password** (no default password), stored as an argon2id hash in a 0600 file.
- `rd-fs::Root`, confined to a root folder with cap-std. Tests cover `..` and symlink escapes.
- `/healthz`, `/api/v1/server`, the UI embedded in the binary, baseline security headers.
- CI, docs, ADRs.
- **Done when:** `cargo test` and `npm run build` pass, and the server serves the UI. ✅

### M1: Sign-in and sessions ✅
- `POST /api/v1/session` (sign in), `DELETE` (sign out), `GET` (who am I).
- Session cookie: random 256-bit id, stored server-side in memory, `HttpOnly`, `Secure` on HTTPS, `SameSite=Strict`. Idle timeout of 12 h, absolute timeout of 7 days.
- Forced password change while `must_change_password` is set. Every API call outside `/api/v1/session` returns `403 password_change_required`.
- CSRF protection: SameSite plus a check of `Origin`/`Sec-Fetch-Site` on every state-changing request.
- Rate limit and lockout: per IP (5 failures, then 30 s doubling to 15 min) and per account (10 failures, then 5 s doubling to 60 s).
- HTTPS: a self-signed certificate is generated on first start (rustls), or the admin gives their own with `--tls-cert` and `--tls-key`. Optional ACME later. Plain HTTP is the default only on loopback. `--behind-proxy` is for a reverse proxy that serves HTTPS.
- `rackdeskd reset-password`: a CLI command run as root on the server, for recovery.
- **Done when:** integration tests cover sign-in, sign-out, the forced change, lockout and CSRF rejection. ✅

### M2: Desktop shell (from the accepted design) ✅
- Design tokens (colour, radius, motion, fonts) as CSS variables, and the shared controls, in `web/`.
- Window manager: open, focus, move, resize, minimise, maximise, snap to a half, z-order, and a keyboard switcher (Alt+`). `Ctrl+Alt+arrows` place a window without a pointer. The layout is kept per account in the browser and restored at sign-in.
- Generic window content: `builtin` now, with `web` and `stream` stubs (see ARCHITECTURE).
- Taskbar (a rail on the left edge), search, notifications, and Settings (theme, accent, wallpaper, change password, about).
- Search is one search for everything (`Ctrl+K`). Each area registers a provider (results and actions). M2 ships apps, settings and actions; later milestones add files, terminal actions, services and containers.
- Files and Terminal are on the taskbar as placeholder windows until M3 and M6.
- Responsive: windows at 1024 px and wider, every window maximised below that. The phone layout (one app at a time, no rail) is postponed.
- Reconnecting banner, with retries that slow down.
- All UI text comes from 1 translation file (`web/src/i18n/en.ts`). v1 ships English only, and contributors can add languages later without code changes.
- **Done when:** Playwright tests open, move and close windows. axe accessibility checks pass in both themes. ✅

### M3: File browser (read) ✅
- `GET /api/v1/fs/list`: paged, sorted by name, size or time, with a name filter and a switch for hidden files. Virtualised list and grid in the UI, so 100k entries scroll smoothly.
- Sidebar (home, root, favourites, disks with usage), breadcrumbs, a typed path, back, forward and up.
- Files search provider: find files by name from the one search. It walks the tree on demand, the home folder first, with limits on time, folders and results. There is no background index.
- Download with HTTP Range (resume, video seeking).
- Preview of images, video, audio, and text with light syntax highlighting. A PDF opens in a browser tab of its own.
- Moved to M5, with the other archive work: folder download as a streamed zip.
- **Done when:** a 100k-file folder lists in under 1 s on a small VPS, and the escape tests pass. ✅ (45 ms by name and 165 ms by size or time on the development machine. Not yet measured on a small VPS.)

### M4: File browser (write) ✅
- Upload: sent in chunks of 4 MiB and resumable, with progress, pause, retry and cancel. Chunks are appended to a hidden temp file in the target folder. When the size is complete the file is synced and renamed into place.
- New folder, rename, move (cut and paste), copy, duplicate, and conflict handling (replace, keep both, cancel).
- Trash with the freedesktop layout, plus restore, delete 1 item and empty.
- Text editor (CodeMirror) with save. A save is refused if the file changed on disk since it was opened.
- Limits: 20 GiB per upload (`--max-upload-bytes`), 8 MiB per chunk, 2 MiB per editor save, 16 uploads at once, and a free-space check before an upload starts.
- Not built: progress for copy, selection of several entries, upload of a folder, a hash check of uploads, and move or trash across disks.
- **Done when:** fuzzed path inputs and upload edge cases (disk full, cancel, duplicate chunk) are covered. ✅

### M5: Privilege split and system features ✅
- `rackdesk-root`: a small program that runs as root and listens on a local socket. It does 4 actions and nothing else: describe an entry, set permission bits, set the owner, and read a part of a file. It serves only the configured user, which the kernel reports (`SO_PEERCRED`).
- `rackdeskd` is meant to run as the unprivileged `rackdesk` user. It warns at start if it runs as root. It uses the root program only when a request has `elevate`, so an action as root is always asked for by the admin.
- Properties dialog with a permissions editor (the 9 plain bits) and owner and group. A refused change can be applied again as administrator. A file the server can't read can be downloaded through the root program.
- Zip and unzip, and folder download as a zip that is made while it is sent. Zip Slip checks, no symlinks, no set-uid bits, and limits on entries and bytes.
- Audit log (`<data_dir>/audit.log`): 1 JSON line for every change to files, every action of the root program, and every sign-in and password change.
- Not built: listing a folder that only root can read, changes to a whole folder tree at once, `tar.gz` archives, and a view of the audit log in the UI.
- The install of the 2 programs, the user account and the systemd units is M7. The layout is in ARCHITECTURE.
- **Done when:** the root program's protocol is fuzzed, and the agent can't act outside the root program's allowlist. ✅

### M6: Terminal ✅
The terminal is the escape hatch: anything the UI can't do yet, the user does here without leaving RackDesk.
- `GET /api/v1/term` upgrades to a WebSocket that carries a PTY. xterm.js in the UI, with resize, copy and paste, and 5,000 lines of scrollback. Each window holds 1 shell; several windows give several shells.
- The setting `--terminal` chooses who starts the shell. `off` (the default): no terminal. `as-user`: `rackdesk-root` starts it as the Linux user it was started with (`--shell-user`). A request can't name another user, and a root shell needs `--allow-root-shell`. `direct`: the server starts it as its own user, for development and for a machine with 1 user.
- A signed-in session opens a terminal with no extra password prompt.
- The WebSocket needs a valid session and passes the same origin check as state-changing requests (no cross-site WebSocket hijacking).
- A shell lives while its window is open. It survives a 60 s disconnect, and a reload finds the same shell again. Sign-out, session expiry and password change close it at once. A shell belongs to the sign-in session that opened it.
- The audit log records each terminal opening and closing. Keystrokes and output are never logged.
- "Open terminal here" in Files. Terminal is in the search as an app.
- Settings has a new section, Activity: the audit log as a table, with a filter.
- Not built: tabs inside 1 window, and terminal actions in the search beyond opening the app.
- **Done when:** integration tests cover unauthenticated and cross-origin WebSocket rejection, and PTY cleanup on close, sign-out and session expiry. ✅ (Close, sign-out and password change are tested. Session expiry is checked every 30 s and on each key press; it has no test of its own, because it would need a wait of 12 h or a fake clock in the session store.)

### M7: Release ✅
- Install script and a systemd unit with hardening (`ProtectSystem`, `NoNewPrivileges` for the agent). ✅
- `.deb`/`.rpm` and a static musl binary. Signed releases with checksums. ✅
- Upgrade path (data dir migrations). ✅
- Measured resource use published: RAM when idle and binary size. ✅ (8.1 MB program, 3.8 MB of RAM after start and 4.1 MB after use, on aarch64. In the README.)
- Security review pass against the security plan. ✅ (16 findings. 13 fixed fully or in part, 3 accepted and listed there as known limits.)
- **Done when:** `scripts/test-release.sh` passes: a changed download is refused, and install, update and uninstall work in a container with systemd. ✅
- **Not done, needs the maintainer:** the release key (`scripts/make-release-key.sh`), the version number, and the first tag. No release is published yet.

## Open source and adoption
The project is built to be published. These items make it easy to try, trust and contribute to.

| When | Item |
|---|---|
| Done | `LICENSE` file (Apache-2.0) |
| Done | `CONTRIBUTING.md` (setup, checks, the working rules below), a root `SECURITY.md` with a private way to report, issue and pull request templates |
| M2 | Screenshots of the real UI in the README, in light and dark |
| Done | A 1-command install script that verifies the signed release. An uninstall command that removes everything RackDesk added |
| Done | A demo mode (`rackdeskd --demo`) with sample data and no access to real files, so people can try it before installing on a server |
| Done | A changelog for every release, and published numbers for RAM use and binary size |
| Done | No telemetry. There is no update check at all in v1. If one is added, it is off until the admin turns it on |
| After v1 | A documented app format (`AppManifest`), so other people can add apps without changing RackDesk |
| After v1 | "Good first issue" labels and a public list of planned work taken from this roadmap |

## After v1 (outlines; each gets full milestones when it starts)

### v1.5: "Why is it broken?"
The most common reasons to SSH in after files and commands. Every app reads data only while its window is open.
- **Services:** systemd units with status, and start, stop, restart, enable and disable through the root program. Failed units are listed first.
- **Logs:** a live, searchable tail of journald and of log files, with filters for unit, level and time.
- **System monitor:** CPU, memory, disk, network and processes, with "end process".
- **Home screen:** what needs attention, worked out when you sign in: a disk almost full, failed services, pending security updates, a certificate about to expire, recent failed sign-ins.
- **Apps open each other:** a service opens its logs or its config file in the editor, saving a config offers to restart its service, and a full-disk warning opens Files at the biggest folder.
- **Phone:** the "is it OK?" view. Home screen first, then restart a service and read the last log lines.

## v1.5 milestones
The order puts the read-only work first. Each later milestone uses the one before it.

### M8: Services (read) ✅
- New crate `rd-services`. It runs `systemctl` with fixed arguments and reads its output. It works as the unprivileged service user.
- `GET /api/v1/services`: every service unit with its state, failed units first. `GET /api/v1/services/unit?name=`: 1 unit with its process id, memory, start time and unit file.
- A unit name from a request is checked against the characters systemd allows before it reaches the command.
- The Services app: a table with a filter, a refresh button and a details pane. It reads the list when the window opens and on refresh. Nothing reloads it by itself.
- Services search provider: find a unit by name from the one search.
- 2 groups in the list. "Your services": units an admin turns on and off, and every failed unit. "System services": parts of systemd and of the base system, folded by default. The rule is a guess from the unit file state and the name.
- Demo mode shows sample services and never runs `systemctl`.
- Known limit: the server needs the D-Bus system bus (`dbus` package) to reach systemd as an unprivileged user.
- Not in this milestone: start, stop, restart, enable and disable (M9), timers, sockets and other unit types, and units of a user session.
- **Done when:** the parser and the name check are tested, the 2 routes are refused without a session, and a browser test opens Services and sees the failed unit first. ✅ (Also checked by hand with systemd 252: an installed server under its real unit lists the real units.)

### M9: Services (actions) ✅
- Start, stop, restart, enable and disable, through `rackdesk-root`. They are 1 new request in `rd-root-proto`, with a row in the security plan.
- The root program checks the unit name itself and runs `systemctl <action> -- <name>` with a time limit of 30 s.
- Stop and disable of `rackdeskd.service` and `rackdesk-root.service` are refused. A restart of them is allowed.
- `POST /api/v1/services/action`. Every action, also a refused one, is written to the audit log as `root.service.<action>`.
- Buttons in the details pane of Services. Stop and disable ask first. Without the root program the buttons are disabled and a line says why.
- The actions work whenever `rackdesk-root` runs. There is no separate setting for them.
- Not in this milestone: reload, mask, and actions on several units at once.
- Known limit: a start is reported as done when systemd has started the process. A service that fails a moment later shows as failed in the list, after the message "started".
- **Done when:** the actions are covered by the tests of the root program, with a CSRF test and an unauthenticated test for the route. ✅ (Also checked by hand: all 5 actions on real units, with an installed server and root program under systemd 252.)

### M10: Logs ✅
- Logs opens on an overview of problems, not on a stream: the number of errors and warnings in 1 hour, 24 hours or 7 days, a bar chart over that time, and a table of the sources with problems, errors first.
- The overview comes from 1 summary route. The server reads the journal once through `rackdesk-root`, counts, and sends no log lines. The read has a limit on lines and on time. It runs when the window opens, on Refresh and on a change of the time range. Nothing repeats it.
- A stream is always of 1 source, over a WebSocket, and starts at the level "warnings and up". The filters are level and time, plus a search in the loaded lines. The whole journal is the last entry in the sidebar.
- Lines that say the same thing are folded into 1 row with a count. The server computes the fold key.
- The stream runs only while a Logs window shows that source.
- A service opens its logs, and Logs opens a service.
- **Not in this milestone:** log files in the sidebar (they still open in Preview), the process id of a line, "lines around a time", and "other sources at this time".
- Reading the journal needs `rackdesk-root`. Without it, Logs says so and shows no lines. Each read is in the audit log as `root.journal.read` or `root.journal.summary`.
- A summary reads at most 20,000 lines, newest first, for at most 5 s. When it stops at a limit, the page says since when it counts. A stream sends at most 1,000 lines first.
- Known limits: the entry "systemd" shows every line that systemd wrote, also those about other units, and those are counted under the other unit in the overview. A source without a unit (for example `sudo`) is in the table but has no stream of its own. While following, a new line that equals an older one joins the older row.
- **Done when:** tests cover the unauthenticated and cross-origin WebSocket, the summary route without a session, the line limit of the summary, the fold key, and the end of the `journalctl` process when the window closes. ✅ (Also checked by hand on a real journal in a container with systemd: the summary, a stream with Follow during a restart of nginx, and that no `journalctl` process is left after the window goes back to the overview.)

### M11: Two-step sign-in ✅
- The admin can turn on a second step for sign-in in Settings. Sign-in then needs the password and a 6-digit code from an authenticator app. It is off by default.
- The codes are TOTP (RFC 6238): HMAC-SHA1, 6 digits, a new code every 30 s. The server accepts the current 30 s step, 1 step before and 1 step after. A code works once.
- `POST /api/v1/session` stays the only sign-in route. The code is checked after the password. The server keeps no half-signed-in state.
- Setup asks for the password, shows the secret as a QR code and as text, and checks 1 code before it saves anything. Turning it on ends every session of the account and gives this browser a new one.
- 10 recovery codes, each usable once. Turning it off needs the password and a code.
- Wrong codes have their own limit per account: 5 failures, then a lock of 30 s that doubles up to 15 min.
- `rackdeskd reset-password` turns the second step off. This is the way back in after a lost phone with no recovery code.
- **Not in this milestone:** passkeys (WebAuthn), a setting that forces the second step on, new recovery codes without turning it off and on again, and "trust this browser".
- **Done when:** tests cover the 4 routes without a session and cross-site, sign-in without a code, a wrong password with a right code, the reuse of a code, the limit on wrong codes, the recovery codes, and that the secret and the codes are in no log. ✅ (The test with a real authenticator app on a phone is still open.)

### M12: System monitor
- CPU, memory, disk, network and processes, read from `/proc` while the window is open. "End process" for processes of the service user, and through `rackdesk-root` for others.
- **Done when:** sampling stops when the last window closes, and a test covers it.

### M13: Home screen and links between apps
- The home screen: a disk almost full, failed services, pending security updates, a certificate about to expire, recent failed sign-ins. It is worked out at sign-in and on refresh.
- A service opens its config file in the editor. Saving a config offers to restart its service. A full-disk warning opens Files at the biggest folder.
- **Done when:** each item on the home screen has a test with a server in that state.

### M14: Phone
- The layout below 640 px: one app at a time and no rail. Home screen first, then restart a service and read the last log lines.
- **Done when:** the browser tests pass at 390 px wide, with the axe checks.

### v2: What runs on the server
- **Containers:** Docker containers and compose projects with status, logs, restart, and a shell into a container.
- **Scheduled jobs:** cron entries and systemd timers, with last run, next run and last result.
- **Updates:** pending package updates with security ones marked, and apply with confirmation.
- Terminal apps (`btop`, `lazygit`…) as launcher entries, and local web UIs proxied into windows.

## Working rules
- **Server-side checks are the security.** The UI hiding a button is never a control.
- Every file operation goes through `rd-fs::Root`. No `std::fs` with paths from requests anywhere else.
- A new endpoint needs an auth test, plus a CSRF test if it changes state.
- Keep the agent light: nothing runs in the background that nobody is looking at.
- Work with the server as it is. RackDesk reads the existing systemd units, containers, cron jobs and configs. It never needs its own layout and never takes the server over.
- Public by default. No feature depends on a private service or a paid tier.
- Apps link to each other. A new app adds its search provider and its "open in…" actions, not just a window.
