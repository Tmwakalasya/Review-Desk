.PHONY: check check-app build app demo dist

build:
	cargo build --offline --locked

check:
	cargo fmt --check
	cargo clippy --offline --locked --all-targets -- -D warnings
	cargo test --offline --locked

# Native onboarding/state tests against the real Rust bridge and CLI.
check-app:
	MACOSX_DEPLOYMENT_TARGET=15.0 cargo build --offline --locked --release --lib --bin review-desk
	swift test --package-path app --skip-update

# build/Review Desk.app
app:
	scripts/build-app.sh

# Open the app on a fresh sample database (your real reviews are untouched).
demo: app
	open -n "build/Review Desk.app" --args --db "$$(scripts/demo.sh)"

# dist/review-desk-<version>-macos-<arch>.zip, for a GitHub release.
dist:
	scripts/package.sh
