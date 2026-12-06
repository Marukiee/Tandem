import Foundation

/// Whether the `TANDEM_*` variables of the development harness are honoured. Another process can start an installed app with any
/// variables, so only the development app ("Tandem Dev", bundle id ending in `.dev`) listens to them.
public enum DebugGate {
    public static func isDevelopmentBundle(_ bundleId: String?) -> Bool {
        bundleId?.hasSuffix(".dev") == true
    }

    public static func enabled(bundleId: String?, environment: [String: String]) -> Bool {
        isDevelopmentBundle(bundleId) && environment.keys.contains { $0.hasPrefix("TANDEM_") }
    }

    /// The variables the app may read: all of them in the development app, none in the installed one.
    public static func visible(bundleId: String?, environment: [String: String]) -> [String: String] {
        enabled(bundleId: bundleId, environment: environment) ? environment : [:]
    }

    /// `TANDEM_DATA_DIR` moves the data folder, which in the installed app would point it at a folder another process chose.
    public static func dataDirectoryOverride(bundleId: String?, environment: [String: String]) -> String? {
        guard isDevelopmentBundle(bundleId), let value = environment["TANDEM_DATA_DIR"], !value.isEmpty else { return nil }
        return value
    }
}
