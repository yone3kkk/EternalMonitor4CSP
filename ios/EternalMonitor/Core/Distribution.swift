import Foundation

/// Where this build reaches people, fixed when it is archived
/// (`scripts/testflight-local.sh --app-store`). App Review runs a store build
/// in the same sandbox as TestFlight, so the receipt can't tell them apart,
/// and Apple turns away store builds that mention TestFlight or a beta.
enum Distribution: Equatable {
    case testFlight
    case appStore
    /// A build someone signs and installs themselves (AltStore, for one).
    /// TestFlight can't update it, so it neither checks for nor offers
    /// TestFlight builds.
    case sideload

    static let current = Distribution(
        infoValue: Bundle.main.object(forInfoDictionaryKey: "EMDistribution") as? String,
        environment: ProcessInfo.processInfo.environment
    )

    /// EternalMonitor's page in the App Store.
    static let appStoreURL = URL(string: "https://apps.apple.com/app/id6774838098")!

    /// "AppStore" or "Sideload" from the archive's build setting. Anything
    /// else, including the empty value of local and test builds, is TestFlight. Debug builds
    /// also take `EM_DISTRIBUTION`, so UI tests can show either.
    init(infoValue: String?, environment: [String: String] = [:]) {
        var value = infoValue
        #if DEBUG
        if let override = environment["EM_DISTRIBUTION"] { value = override }
        #endif
        switch value {
        case "AppStore": self = .appStore
        case "Sideload": self = .sideload
        default: self = .testFlight
        }
    }
}
