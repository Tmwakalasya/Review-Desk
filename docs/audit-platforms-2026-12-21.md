# Cross-platform delivery audit — 2026-12-21

This is a source/configuration audit. CI configuration is evidence of intended
coverage, not proof that this commit passed CI or installed-app acceptance.

| Platform | Architecture/build target | Desktop architecture | Delivery and validation |
| --- | --- | --- | --- |
| macOS | macos-15 runner; local host ARM64 | Native Swift app, shared Rust core | Existing Rust/app tests and local app-bundle build; signing/notarization and clean-machine acceptance remain release gates |
| Windows | x86_64 MSVC, windows-2025 runner | Tauri 2, WebView2, shared Rust bridge | Existing backend/frontend checks and unsigned current-user NSIS installer; installed Windows 10/11 acceptance required |
| Linux | x86_64, Ubuntu 24.04 | Tauri 2, WebKitGTK 4.1, shared Rust bridge | New frontend/backend checks, Debian build, package inspection and apt installation; graphical acceptance pending |

Windows ARM64, Linux ARM64, macOS Intel/universal delivery and broader Linux
distributions are not established by the current runner set. A passing build
cannot establish native UI parity or OS/architecture compatibility.

## Findings

- Linux previously had shared Rust checks only. The new Linux workflow builds
  the desktop and an installable Debian artifact on every PR and manual dispatch.
- Linux packaging overrides NSIS only on Linux. Windows retains the existing
  installer configuration and workflow. Artifacts are unsigned CI downloads.
- The Tauri backend calls the Rust library in-process. CLI/MCP integration still
  requires a separately installed CLI on PATH; desktop packaging alone does not
  deliver the full command-line installation experience.
- Native macOS and Tauri have distinct UI implementations. Feature parity needs
  behavior-level testing on each, including stale approvals, refresh, drafts,
  tutorial isolation, file navigation and error handling.
- Linux uses the shared database path resolver and requires system Git and a
  graphical WebKitGTK session. PATH differences between menu and terminal launch
  deserve explicit acceptance testing.
- The Tauri crate currently has no committed independent Cargo.lock. Its CI
  dependency resolution is less reproducible than the root crate's locked build;
  consolidating dependency locking remains follow-up work.

## Delivery gates

Run clean-machine install, launch, upgrade, uninstall and data-persistence checks
on each supported architecture. Verify accessibility, keyboard/clipboard,
scaling, long and Unicode paths, and agent setup from a GUI launch environment.
Record package hashes and actual OS versions with results. Linux-specific steps
are in [linux.md](linux.md). Windows guidance remains in [windows.md](windows.md).

No OS runtime acceptance, signing, notarization or published release is claimed
by this audit. This change must target dev; it does not merge main or release.
