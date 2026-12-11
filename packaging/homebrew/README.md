# Homebrew Cask Distribution for Review Desk

This directory holds the Homebrew Cask template for installing **Review Desk**
(`Review Desk.app` + the bundled signed `review-desk` CLI) on Apple silicon Macs
running macOS 15 (Sequoia) or later.

## Installing (once the tap is published)

```sh
brew install --cask tmwakalasya/tap/review-desk
```

Or in two steps:

```sh
brew tap tmwakalasya/tap
brew install --cask review-desk
```

Homebrew installs `Review Desk.app` into `/Applications` and symlinks the
bundled CLI binary (`Review Desk.app/Contents/MacOS/review-desk`) onto your
`PATH`.

## Setting up the `Tmwakalasya/homebrew-tap` repository

Homebrew resolves `tmwakalasya/tap/review-desk` to a GitHub repository named
**`Tmwakalasya/homebrew-tap`** containing `Casks/review-desk.rb`.

1. Create a public GitHub repository named `Tmwakalasya/homebrew-tap`.
2. Add the cask file at `Casks/review-desk.rb` starting from
   `packaging/homebrew/review-desk.rb`.

## Release update checklist

After signing, notarizing, and publishing a GitHub Release archive with
`scripts/package.sh`:

1. Compute the SHA-256 digest of the published archive:

   ```sh
   shasum -a 256 dist/review-desk-0.7.0-macos-arm64.zip
   ```

2. Update `Casks/review-desk.rb` in `Tmwakalasya/homebrew-tap` (and keep
   `packaging/homebrew/review-desk.rb` in sync):
   - Set `version "0.7.0"` (matching the GitHub release tag `v0.7.0`).
   - Replace `sha256 :no_check` with the exact 64-character hex digest string,
     e.g. `sha256 "<hex-digest>"`. (`brew audit --cask --strict` requires a
     pinned SHA-256 on versioned releases.)

3. Validate the cask locally before pushing to the tap:

   ```sh
   ruby -c Casks/review-desk.rb
   brew audit --cask --strict tmwakalasya/tap/review-desk
   brew style Casks/review-desk.rb
   ```

4. Smoke-test install and uninstall on an Apple silicon Mac (macOS 15+):

   ```sh
   brew install --cask tmwakalasya/tap/review-desk
   review-desk --version
   spctl --assess --type execute "/Applications/Review Desk.app"
   brew uninstall --cask review-desk
   ```

## Local review data safety

Neither `brew uninstall --cask review-desk` nor
`brew uninstall --zap --cask review-desk` removes
`~/Library/Application Support/Review Desk/reviews.db`. This prevents accidental
loss of local review history and captured diffs.

To export a review before removing local data:

```sh
review-desk export <review-id> --output review.json
```

To remove the default database manually after quitting Review Desk:

```sh
rm -f -- "$HOME/Library/Application Support/Review Desk/reviews.db"
```

See [docs/privacy.md](../../docs/privacy.md) for full details on SQLite upgrade
backups, WAL sidecars, and per-repo agent instruction files.
