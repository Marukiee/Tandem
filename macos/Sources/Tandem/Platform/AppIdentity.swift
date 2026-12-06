import Foundation
import TandemLogic

/// Tells the installed app apart from a development build.
///
/// A debug build carries the bundle id `nl.markmaaktmedia.Tandem.dev`, so macOS gives it
/// its own preferences and permissions. Its data folder must differ too, otherwise a test
/// run would read and rewrite the identity and pairings of the Tandem that is installed.
enum AppIdentity {
    static var isDevelopmentBuild: Bool {
        Bundle.main.bundleIdentifier?.hasSuffix(".dev") == true
    }

    /// The `TANDEM_*` variables of this process, or none in the installed app (see `DebugGate`): every read of them goes through here.
    static let debugEnvironment: [String: String] = DebugGate.visible(
        bundleId: Bundle.main.bundleIdentifier, environment: ProcessInfo.processInfo.environment
    )

    /// The name shown in the window, so a development build cannot be mistaken for the real one.
    static var displayName: String {
        isDevelopmentBuild ? "Tandem Dev" : "Tandem"
    }

    /// The folder for this app's data. `TANDEM_DATA_DIR` overrides it for tests, in the development app only.
    static func dataDirectory() -> URL {
        if let override = DebugGate.dataDirectoryOverride(bundleId: Bundle.main.bundleIdentifier, environment: ProcessInfo.processInfo.environment) {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent(isDevelopmentBuild ? "Tandem-Dev" : "Tandem", isDirectory: true)
    }
}
