# Linux desktop foundation

The Linux desktop uses the same Tauri 2 frontend and Rust bridge as Windows.
The initial package target is an unsigned x86_64 `.deb` built on Ubuntu 24.04.
This is a build/installation validation target, not completed desktop acceptance
or a claim of compatibility with every Debian-based distribution.

## Build

Install Rust 1.93.1, Node.js 22, npm and Git. On Ubuntu 24.04:

```sh
sudo apt-get update
sudo apt-get install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev librsvg2-dev libayatana-appindicator3-dev
npm --prefix web ci
npm --prefix web run typecheck
npm --prefix web test
npm --prefix web run build
cargo test --manifest-path src-tauri/Cargo.toml
npx --prefix web tauri build --config src-tauri/tauri.conf.json --bundles deb
```

Tauri automatically merges `src-tauri/tauri.linux.conf.json` on Linux. The
platform override selects Debian packaging and a PNG extracted from the existing
application icon; Windows retains NSIS and its ICO. Git is an explicit package
runtime dependency; Tauri adds its normal WebKitGTK/system dependencies.
See [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and
[Debian packaging](https://v2.tauri.app/distribute/debian/).

Install with `sudo apt install ./src-tauri/target/release/bundle/deb/*.deb`.
Launch Review Desk from the desktop menu. A graphical session with WebKitGTK 4.1
is required. CI installs the package but does not launch a graphical session.
The desktop embeds the Rust library, not the `review-desk` CLI; install the CLI
separately with `cargo install --path . --locked` for shell/MCP integrations and
ensure it is on the invoking agent's PATH.

## Acceptance still required

On a clean Ubuntu 24.04 x64 desktop, test installation, menu icon/launch, tutorial,
repository selection (including spaces and Unicode), refresh, diff navigation,
comments, approval, reopen/persistence, CLI/MCP interoperability, upgrade and
uninstall. Test both Wayland and X11, keyboard shortcuts, clipboard, scaling,
contrast and WebKit rendering. Record OS, architecture and package commit.

The application honors REVIEW_DESK_DB and otherwise uses the shared core's
platform data-path logic. GUI launch environments may have a different PATH from
an interactive shell. Git must remain available. No runtime acceptance was
performed on Linux during this change (development host: macOS ARM64).

ARM64, older Ubuntu releases, other distributions, RPM, AppImage and Flatpak
remain unvalidated. Build on the oldest supported distribution before broadening
compatibility claims: newer glibc/WebKit build dependencies can exclude older
systems. No signing, update service, release upload or publication is added.
