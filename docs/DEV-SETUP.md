# Development setup

Works on macOS and Linux. The file layer uses cap-std, so no Linux VM is needed until system features (M5).

## Needs
Rust stable (`rust-toolchain.toml`), Node 20+.

## Run
```sh
# terminal 1: the server (prints the admin password on first start)
cargo run -p rackdeskd -- --data-dir ./dev-data

# terminal 2: the UI with hot reload, proxying /api to the server
cd web && npm install && npm run dev      # http://localhost:5173
```
To test the single binary: `cd web && npm run build`, then open http://127.0.0.1:7171.
Lost the dev password? Delete `./dev-data` and restart, or run `cargo run -p rackdeskd -- reset-password`.

`make run`, `make web` and `make check` do the same as the commands on this page. `make help` lists all of them.

## Sign-in during development
- Open the UI, sign in as `admin` with the printed password, and choose a new password (12 characters or more).
- Sessions are kept in memory. Restarting the server signs you out.
- 5 wrong passwords lock your IP address for 30 s, and longer each time after that. Restart the server to clear the lock.
- The dev server uses plain HTTP, because it listens on loopback. To test HTTPS: `cargo run -p rackdeskd -- --tls on`, then open https://127.0.0.1:7171. The browser warns about the self-signed certificate. The server prints the SHA-256 fingerprint to compare.
- `curl` needs an `Origin` header on POST and DELETE, or the CSRF check refuses the request: `-H 'Origin: http://127.0.0.1:7171'`.

## Checks (same as CI)
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace          # also regenerates web/src/api/generated/*.ts
cd web && npm run lint && npm run build
```

## The file browser during development
- The file browser shows the folder given by `--files-root`. The default is `/`, so on your own machine a signed-in session can read every file your user can read.
- To limit it: `cargo run -p rackdeskd -- --files-root ~/some-folder`.
- The timing test for a folder with 100,000 files is slow to set up, so it runs only on request: `cargo test -p rd-fs --release -- --ignored --nocapture`.

## The root program during development
- The root program runs on Linux only. On macOS it builds, and it stops at start with a message.
- `make test-linux` lints and tests the root program, `rd-fs` and the server in a Linux container, as root. It needs Docker. The first run takes a few minutes; later runs use cached builds.
- Without a root program, everything else works. A change that needs root shows "the server may not make this change".
- To try it by hand on a Linux machine:
  ```sh
  sudo target/debug/rackdesk-root --socket /tmp/rd-root.sock --allow-uid $(id -u) --files-root /
  cargo run -p rackdeskd -- --root-socket /tmp/rd-root.sock
  ```
- The audit log of the dev server is `./dev-data/audit.log`.

## The terminal during development
- `make run` starts the server with `--terminal direct`. The shell then runs as your own user, on macOS and on Linux.
- Without that setting the terminal is off, and the Terminal window says so.
- `make web` proxies the terminal WebSocket to the server too.
- In a terminal window, `Ctrl+K` goes to the shell. The search opens with `Cmd+K` or with its button.

## Browser tests
```sh
make e2e      # builds the UI and the server, then runs Playwright
```
The tests start their own server on port 7273 with a temporary data folder, so they don't touch `./dev-data`. They cover sign-in, the window manager, search, Settings, and the axe accessibility checks in light and dark. The first run downloads a test browser (about 100 MB).

To run 1 test: `cd web && npx playwright test -g "snaps"`. To watch it: add `--headed`.

## Adding an API type
Add it in `crates/rd-api` with `#[derive(TS)] #[ts(export)]`, run `cargo test -p rd-api`, and commit the generated `.ts` file. CI fails if the generated files are stale.
