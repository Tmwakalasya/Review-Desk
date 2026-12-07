// swift-tools-version: 6.0
import Foundation
import PackageDescription

// The Rust core is built by `cargo build --release --lib` in the repository root.
let repositoryRoot = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .path

let package = Package(
    name: "ReviewDesk",
    platforms: [.macOS(.v15)],
    targets: [
        .target(name: "CReviewDesk", path: "Sources/CReviewDesk"),
        .executableTarget(
            name: "ReviewDesk",
            dependencies: ["CReviewDesk"],
            path: "Sources/ReviewDesk",
            resources: [.copy("Resources")],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags(["-L", "\(repositoryRoot)/target/release"]),
                .linkedLibrary("review_desk"),
            ]
        ),
        .testTarget(
            name: "ReviewDeskTests",
            dependencies: ["ReviewDesk"],
            path: "Tests/ReviewDeskTests",
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .unsafeFlags(["-L", "\(repositoryRoot)/target/release"]),
                .linkedLibrary("review_desk"),
            ]
        ),
    ]
)
