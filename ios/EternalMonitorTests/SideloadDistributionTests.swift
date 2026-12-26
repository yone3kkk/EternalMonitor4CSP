import XCTest
@testable import EternalMonitor

/// A build signed and installed by its user (fork/ AltStore builds archive
/// with ETERNAL_DISTRIBUTION=Sideload): TestFlight can't update it, so
/// `Trouble` and the About page don't send the user there.
final class SideloadDistributionTests: XCTestCase {
    func testTheBuildSettingNamesASideloadBuild() {
        XCTAssertEqual(Distribution(infoValue: "Sideload"), .sideload)
        XCTAssertEqual(Distribution(infoValue: "AppStore"), .appStore)
        for other in ["TestFlight", "", "sideload", nil] as [String?] {
            XCTAssertEqual(Distribution(infoValue: other), .testFlight, other ?? "nil")
        }
    }
}
