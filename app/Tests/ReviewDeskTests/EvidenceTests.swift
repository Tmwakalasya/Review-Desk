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
}
