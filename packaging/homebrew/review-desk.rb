cask "review-desk" do
  arch arm: "arm64"

  version "0.8.0"
  # Replace `:no_check` with the SHA-256 of the signed, notarized release archive
  # before publishing this cask to `Tmwakalasya/homebrew-tap`:
  #   shasum -a 256 dist/review-desk-0.8.0-macos-arm64.zip
  sha256 :no_check

  url "https://github.com/Tmwakalasya/Review-Desk/releases/download/v#{version}/review-desk-#{version}-macos-#{arch}.zip"
  name "Review Desk"
  desc "Local-first code review app and CLI for coding agents"
  homepage "https://review-desk.io/"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on arch: :arm64
  depends_on macos: ">= :sequoia"

  # scripts/package.sh archives the versioned staging directory via `ditto --keepParent`,
  # so the app bundle lives inside `review-desk-#{version}-macos-#{arch}/` inside the zip.
  app "review-desk-#{version}-macos-#{arch}/Review Desk.app"
  binary "#{appdir}/Review Desk.app/Contents/MacOS/review-desk"

  # Standard `brew uninstall --cask review-desk` removes only the app bundle and CLI
  # symlink. `brew uninstall --zap --cask review-desk` removes macOS preference/cache
  # files below and intentionally does NOT auto-delete your local review database
  # (`~/Library/Application Support/Review Desk/reviews.db`); see caveats and docs/privacy.md.
  zap trash: [
    "~/Library/Preferences/io.github.tmwakalasya.ReviewDesk.plist",
    "~/Library/Caches/io.github.tmwakalasya.ReviewDesk",
    "~/Library/Saved Application State/io.github.tmwakalasya.ReviewDesk.savedState",
  ]

  caveats <<~EOS
    Your local review database is stored at:
      ~/Library/Application Support/Review Desk/reviews.db

    Neither `brew uninstall` nor `brew uninstall --zap` deletes this file
    automatically so your review history and captured diffs are never lost
    unexpectedly. Export reviews first with `review-desk export <id>`, or
    remove the database manually after quitting Review Desk.
  EOS
end
