# Architecture

## Components
| Part | Language | Role |
|---|---|---|
| `crates/rd-api` | Rust | The API contract. Types are exported to `web/src/api/generated/*.ts` by ts-rs |
| `crates/rd-fs` | Rust | All file access, confined beneath one root (cap-std) |
| `crates/rd-auth` | Rust | Accounts: initial password, argon2id, credential store, sessions in memory, limit on password guessing, the codes of the two-step sign-in |
| `crates/rd-services` | Rust (no async) | Reads the systemd service units by running `systemctl`. The root program uses it to change a service |
| `crates/rd-logs` | Rust (no async) | Builds the `journalctl` command for the root program, parses its lines, computes the fold key of a message and counts errors and warnings |
| `crates/rackdeskd` | Rust (tokio + axum) | The server: HTTP API, WebSockets (terminal from M6), embedded UI |
| `crates/rd-root-proto` | Rust | The messages between the server and the root program, and their framing |
| `crates/rackdesk-root` | Rust (no async) | Small root program for a fixed list of actions: stat, chmod, chown, read, and start, stop, restart, enable and disable of a service. From M6 it also starts the terminal's shell as a configured Linux user |
| `web/` | React + TypeScript + Vite | The desktop shell and the built-in apps |

## Request flow
```text
Browser: React desktop shell (windows, taskbar) + apps (Files, Settings…)
   │  HTTPS: REST (JSON) for actions; WebSocket for live data (terminal in M6, logs and metrics in v1.5)
   ▼
rackdeskd (user "rackdesk", unprivileged from M5)
   ├── CSRF check on every state-changing request
   ├── auth: session cookie -> account. Every API route outside `/session` needs a session
   ├── rd-fs::Root ──► files beneath the configured root
   ├── rd-services ──► `systemctl`, read only, while a Services window asks
   ├── rd-logs ──► parses and counts journal lines that the root program sends
   ├── app runner (v2+) ──► terminal programs, local web UIs, GUI apps
   │  unix socket, SO_PEERCRED (M5)
   ▼
rackdesk-root (root): chmod/chown, privileged reads, services, `journalctl`. An allowlist, nothing else
```

## UI: windows are generic
Every window has the same chrome and holds one type of content:

| Content | Holds | Version |
|---|---|---|
| `builtin` | A React component from the bundle (Files, Settings, Terminal) | v1 |
| `web` | An iframe showing a local web app, reverse-proxied by rackdeskd on its own subdomain or port | v2 |
| `stream` | A remote GUI window streamed over WebRTC (video plus input) | v4 |

So stock apps later need a new content type and a runner, not a redesign.

## UI: where state lives
| State | Kept in | Why |
|---|---|---|
| Session | An `HttpOnly` cookie and the server's memory | JavaScript never sees it |
| Favourite folders | `localStorage`, 1 entry per account | Small, and not secret |
| Window layout | `localStorage`, 1 entry per account | Window positions depend on the screen, so they belong to the browser |
| Theme, accent, wallpaper | `localStorage` | The sign-in page uses them before anyone is signed in |
| Everything else | The server, read when a window opens | Nothing polls in the background |

Data read from `localStorage` is treated as untrusted: every field is checked and unknown values are dropped.

## Apps are generic too
`rd_api::AppManifest` = id, name, icon, `AppKind` (`builtin` | `tui` | `web` | `gui`) and `Requirements` (RAM, CPUs, GPU). In v3, the server reports its capabilities, and the store compares them with each app's requirements.

The app runner (v2) is one supervisor. It starts an app when its window opens and stops it when the window closes, with cgroup limits per app. It's built so it can later use the namespace and cgroup work from `~/projects/sandbox`.

## Data layout (production)
Paths are those of `install.sh`. The `.deb` and `.rpm` packages use `/usr/bin` and `/usr/lib/systemd/system`.
```text
/usr/local/bin/rackdeskd                   the server, with the UI embedded
/usr/local/bin/rackdesk-root             the root program
/usr/local/sbin/rackdesk-uninstall         removes everything on this list
/etc/systemd/system/rackdeskd.service      the unit of the server
/etc/systemd/system/rackdesk-root.service  the unit of the root program. Not enabled by default
/etc/rackdesk/rackdesk.env                 the settings, as environment variables. Both units read it
/var/lib/rackdesk/                         0700, owned by the service user: the data folder
/var/lib/rackdesk/version                  the layout version of the data folder
/var/lib/rackdesk/credentials.json         0600, argon2id hashes only
/var/lib/rackdesk/tls/                     the self-signed certificate (cert.pem) and its key (key.pem, 0600)
/var/lib/rackdesk/audit.log                0600, 1 JSON line per change
/run/rackdesk/root.sock                  0600, owned by the service user. The root program listens here
<target folder>/.rd-upload-*.part          an upload in progress. In the target folder, so the final rename is on 1 disk
~/.local/share/Trash/                      the trash (freedesktop layout). `<files root>/.Trash-<uid>` if the home folder is outside the files root
```

## Users and rights (production)
| Program | Runs as | Started by |
|---|---|---|
| `rackdeskd` | `rackdesk`, a system user with no special rights, no shell and no home folder. Or the user given to the installer with `--user` | `rackdeskd.service`, with the limits listed in the unit file |
| `rackdesk-root` | `root` | `rackdesk-root.service`, only after `--with-root` or `--shell-user` |
| A terminal shell | The user from `RACKDESK_SHELL_USER` | The root program, with `runuser -l`, when the server runs with `RACKDESK_TERMINAL=as-user` |

- The root program is optional. Without it, the server does nothing as root, and a change that the system refuses stays refused.
- As `rackdesk`, the file browser can read what every user can read and change only what that user may change. `--user <name>` gives it the rights of an existing user instead.
- The 2 programs can have different files roots. The root program's root should be the smallest folder that the admin needs.

## Install, update and release
- `install.sh` downloads the archive for the processor, checks the signed list of checksums, installs the files above, creates the account with `rackdeskd init` and starts the service. A second run updates the programs and keeps the settings and the data.
- At start, `rackdeskd` brings the data folder to its current layout (`datadir.rs`). A folder from a newer release is refused.
- The programs are linked statically against musl, for x86_64 and aarch64. They need no library from the system.
- A version tag starts the `release` workflow. It builds, signs and creates a draft release.
- `rackdeskd --demo` runs with sample files in a temporary folder, for trying it without an install.

## Choices
- 0001: Rust (axum) for the server, React + TypeScript for the UI, and one binary.
- 0002: cap-std for all file access.
- 0003: random initial password, never a default one.
- 0004: sessions are kept in memory, not on disk.
- 0005: plain CSS with design tokens, no CSS framework.
- 0006: releases are signed with an ECDSA key and checked with openssl.
- 0007: services are read by running `systemctl`, not over D-Bus.

## Keeping it light
- One process at idle. The UI is static files served from memory.
- Metrics are sampled only while a window is subscribed to them.
- Apps run only while their window is open (v2+).
- The frontend's size affects only the first download (assets are cached immutably by content hash), not server RAM.

## Two-step sign-in
- The admin can turn on a second step in Settings. Sign-in then needs the password and a 6-digit code from an authenticator app (TOTP, RFC 6238: HMAC-SHA1, 30 s).
- `POST /api/v1/session` is the only sign-in route. Its body has an optional `code`. A right password with no code gives `401 totp_required`, and the UI sends the password and the code together. The server keeps no half-signed-in state.
- The secret, the last used 30 s step and the hashes of 10 recovery codes are in `credentials.json`, in an optional field. A file without the field means "off", so no migration of the data folder is needed.
- Turning it on takes 2 requests: `POST /api/v1/account/totp/setup` checks the password and makes a secret that stays in memory, and `POST /api/v1/account/totp/enable` checks the first code and saves. `DELETE /api/v1/account/totp` needs the password and a code. `GET /api/v1/account/totp` gives the state.
- The QR code is drawn in the browser. The library is loaded when the setup dialog opens.
- `rackdeskd reset-password` turns the second step off.

## Logs

The journal of other services can be read by root only, so every read goes through `rackdesk-root`.

| Route | What it does |
|---|---|
| `GET /api/v1/logs/summary?since_secs=` | 1 read of the warnings and errors of the time range, newest first. The server counts them by source and by time and sends counts and 1 message per source. No log lines. At most 20,000 lines and 5 s. At most 2 run at once |
| `GET /api/v1/logs` (WebSocket) | The lines of 1 source, or of the whole journal. At most 1,000 lines first, then new lines if `follow` is set. At most 6 streams at once |

- The root program gets a `Journal` request with a checked query. It starts `journalctl` with fixed arguments and sends its output as it is. The connection is the stream. When the server closes it, the root program stops `journalctl`.
- A query holds a unit name (checked characters and a fixed list of endings), or `kernel`, a level from a fixed list, and numbers. No free text reaches the command.
- The server parses the lines without root. It removes terminal colour codes and gives each line a fold key: a hash of the message without its addresses, UUIDs, long hex texts and numbers of 2 or more digits. The UI shows lines with the same source, level and key as 1 row.
- Nothing reads the journal without a request. The summary runs when a Logs window opens, on Refresh and on a change of the time range. A stream is open only while a window shows that source.
- The WebSocket checks the session and the origin itself, and checks every 30 s that the session still exists.
- Demo mode answers from sample lines and runs no program.
