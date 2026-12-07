highlight.js 11.12.0 (BSD-3-Clause; see LICENSE)

Official common-language browser bundle, downloaded without modification:
https://raw.githubusercontent.com/highlightjs/cdn-release/11.12.0/build/highlight.min.js
SHA-256: 8ab71eb09c51f501e5e25157d9cff100e46cc29bcbfc744d0b746d451fca7f53

License source:
https://raw.githubusercontent.com/highlightjs/highlight.js/11.12.0/LICENSE

tokenize.js is Review Desk's adapter. It uses highlight.js's public highlight()
API, converts its escaped span markup into text tokens, and never evaluates
reviewed source. JavaScriptCore has no DOM, network, filesystem or host callbacks.
Swift verifies that concatenating the tokens reproduces the source before using
any colors. Unknown languages and files over 256 KiB or with lines over 10,000
UTF-16 code units remain plain text. Syntax colors do not change stored reviews.

To update, replace the pinned bundle and license from the official release,
record its version/checksum here, and run make check-app and make app. Verify
the packaged app as well as the Swift test binary: both must contain the resource
bundle. No npm install or runtime download is needed.
