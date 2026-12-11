import AppKit
import XCTest
@testable import ReviewDesk

final class EvidenceTests: XCTestCase {
    func testEvidenceDecodesAndExposesProvenanceAndVerificationState() throws {
        let data = #"{"id":7,"digest":"abc123","provider":"cargo","check":"cargo test","result":"passed","started_at":100,"finished_at":110,"provenance":"github_actions","run_id":"run-7","verified":false,"stale":true}"#.data(using: .utf8)!
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let evidence = try decoder.decode(Evidence.self, from: data)
        XCTAssertEqual(evidence.provenanceLabel, "github actions")
        XCTAssertEqual(evidence.startedAt, 100)
        XCTAssertEqual(evidence.finishedAt, 110)
        XCTAssertFalse(evidence.verified)
        XCTAssertTrue(evidence.stale)
    }

    func testAttentionSignalIsExplicitlyAdvisory() throws {
        let data = #"{"code":"snapshot_changed","level":"high","title":"Snapshot changed since capture","detail":"Inspect the latest round.","advisory":true}"#.data(using: .utf8)!
        let signal = try JSONDecoder().decode(AttentionSignal.self, from: data)
        XCTAssertEqual(signal.code, "snapshot_changed")
        XCTAssertEqual(signal.level, .high)
        XCTAssertTrue(signal.advisory)
    }

    func testAttentionLevelSymbolsAreValidSFSymbols() {
        XCTAssertEqual(AttentionLevel.high.symbol, "exclamationmark.octagon.fill")
        for level in AttentionLevel.allCases {
            XCTAssertNotNil(
                NSImage(systemSymbolName: level.symbol, accessibilityDescription: nil),
                "Expected valid SF Symbol for \(level): \(level.symbol)"
            )
        }
    }
}
