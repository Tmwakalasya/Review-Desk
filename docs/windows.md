# Windows development and release

Review Desk's Windows desktop app uses the shared Rust core through Tauri 2.
The application stores its database at `%LOCALAPPDATA%\Review Desk\reviews.db`
unless `REVIEW_DESK_DB` is set.

## Prerequisites

- Windows 10/11 with Git.
- Rust 1.93.1 with the MSVC target.
- Visual Studio Build Tools with Desktop development with C++ and a Windows SDK.
- Node.js and npm.
- WebView2 Runtime (normally present on supported Windows installations).

Validate the frontend and Rust core with:

```powershell
npm --prefix web install
npm --prefix web run typecheck
npm --prefix web run build
npm --prefix web test
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo check --manifest-path src-tauri/Cargo.toml
```

Start the local desktop app with:

```powershell
npx --prefix web tauri dev --config src-tauri/tauri.conf.json
```

## Building an installer

```powershell
npm --prefix web run build
npx --prefix web tauri build --config src-tauri/tauri.conf.json
```

The current configuration produces a per-user NSIS installer under
`src-tauri/target/release/bundle/nsis/`. The installer is unsigned and is not
published by the validation workflow. Signing, update delivery, and WinGet
publication are later release milestones.

User data is kept in Local AppData and is not removed by uninstall. The normal
build target is x64; validate ARM64 separately before publishing an artifact.
See [the acceptance checklist](windows-acceptance.md).
