import XCTest
@testable import EternalMonitor

/// A build signed and installed by its user (fork/ AltStore builds archive
/// with ETERNAL_DISTRIBUTION=Sideload): TestFlight can't update it, so
/// nothing sends the user there.
final class SideloadDistributionTests: XCTestCase {
    func testTheBuildSettingNamesASideloadBuild() {
        XCTAssertEqual(Distribution(infoValue: "Sideload"), .sideload)
        XCTAssertEqual(Distribution(infoValue: "AppStore"), .appStore)
        for other in ["TestFlight", "", "sideload", nil] as [String?] {
            XCTAssertEqual(Distribution(infoValue: other), .testFlight, other ?? "nil")
        }
    }

    func testAnOlderSideloadedAppIsSentWhereItWasInstalledFrom() {
        let message = VersionMismatch.iPadOlder.message(for: .sideload)
        XCTAssertTrue(message.contains("AltStore"), message)
        XCTAssertFalse(message.contains("TestFlight"), message)
        XCTAssertFalse(message.contains("App Store"), message)
        // The PC side's own advice is the same whatever installed the app.
        XCTAssertEqual(VersionMismatch.pcOlder.message(for: .sideload),
                       VersionMismatch.pcOlder.message(for: .testFlight))
    }
}
