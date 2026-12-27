# Changelog

Every release is listed here, newest first. A release note says what changed for a person who runs RackDesk, not how the code changed.

Version numbers follow `MAJOR.MINOR.PATCH`. A change that needs an action from the admin is marked **Action needed**.

## Unreleased

The first public release.

### Added
- **Desktop in the browser.** Windows that move, resize, minimise and maximise, a taskbar, and search with Ctrl K. Light and dark themes.
- **File browser.** List, upload (in parts, with resume), download, copy, move, rename, delete to a trash, and restore. Zip archives: create, extract and download a folder as zip. Preview of pictures, video, audio and PDF.
- **Text editor** with syntax colours. A save never overwrites a change made by someone else.
- **Terminal.** A shell on the server. A reload of the page returns to the same shell. Off by default.
- **Permissions editor.** Change the mode and the owner of a file.
- **Activity view.** Every change, who made it, from which address, and if it was refused.
- **Root program** (`rackdesk-root`). An optional second program that does a fixed list of actions as root, so the server itself runs with no special rights.
- **Installer.** `install.sh` checks the signature of the release before it installs anything. `rackdesk-uninstall` removes everything the installer added.
- **Packages.** `.deb` and `.rpm` files, and a static program for x86_64 and aarch64.
- **Demo mode.** `rackdeskd --demo` runs with sample files and no access to the real files of the machine.
- **Username of the admin account.** It is `admin` at first. Change it in Settings > Account. `rackdeskd reset-password` keeps the chosen name.
- **Services.** A list of the systemd services of the server, failed ones first, with the details of each one. Parts of the system are in a folded group of their own. With `rackdesk-root` (`--with-root`): start, stop, restart, enable and disable. Listing needs the `dbus` package on the server.
- **Logs.** Opens on what went wrong: the number of errors and warnings in 1 hour, 24 hours or 7 days, a chart over that time, and the sources with problems. A source shows its own lines, with equal lines folded into 1 row with a count, filters for level and time, a search, and Follow for new lines. Services opens the logs of a service. Needs `rackdesk-root` (`--with-root`).
- **Two-step sign-in.** Turn it on in Settings > Account. Sign-in then needs the password and a 6-digit code from an authenticator app, such as Google Authenticator, Aegis or 1Password. Setup gives 10 recovery codes for a lost phone. `rackdeskd reset-password` turns it off. It is off by default.
- **`rackdeskd init`** creates the admin account and prints the password, without starting the server.

### Security
- No default password. A random password of 20 characters is made at the first start and must be changed at the first sign-in.
- The server listens on 127.0.0.1 unless another address is set. On any other address it uses HTTPS.
- Failed sign-ins lock the address and the account for a growing time.
- With two-step sign-in on, a code works once, and 5 wrong codes lock the code check for a growing time.
- All file access is confined beneath 1 folder. No path and no symlink leads outside it.
- When systemd starts the server, the first password is not printed, because that output is kept in the system journal.
- RackDesk sends no data to anyone. There is no telemetry and no update check.
