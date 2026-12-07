.PHONY: check build app demo

build:
	cargo build --offline --locked

check:
	cargo fmt --check
	cargo clippy --offline --locked --all-targets -- -D warnings
	cargo test --offline --locked

# build/Review Desk.app
app:
	scripts/build-app.sh

# Open the app on a fresh sample database (your real reviews are untouched).
demo: app
	open -n "build/Review Desk.app" --args --db "$$(scripts/demo.sh)"
