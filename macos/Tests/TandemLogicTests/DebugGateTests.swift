import Testing
import TandemLogic

@Suite struct DebugGateTests {
    private let everything = [
        "TANDEM_DEBUG_DIR": "/tmp/x", "TANDEM_DEBUG_SCREEN": "always", "TANDEM_DEBUG_LOCKED": "/tmp/l",
        "TANDEM_DATA_DIR": "/tmp/d", "TANDEM_UPDATE_TEST_FROM": "0.0.1",
    ]

    @Test func theInstalledAppIgnoresEveryVariable() {
        let release = "nl.markmaaktmedia.Tandem"
        #expect(!DebugGate.enabled(bundleId: release, environment: everything))
        #expect(DebugGate.visible(bundleId: release, environment: everything).isEmpty)
        #expect(DebugGate.dataDirectoryOverride(bundleId: release, environment: everything) == nil)
        #expect(!DebugGate.enabled(bundleId: nil, environment: everything))
    }

    @Test func theDevelopmentAppKeepsListening() {
        let dev = "nl.markmaaktmedia.Tandem.dev"
        #expect(DebugGate.enabled(bundleId: dev, environment: everything))
        #expect(DebugGate.visible(bundleId: dev, environment: everything) == everything)
        #expect(DebugGate.dataDirectoryOverride(bundleId: dev, environment: everything) == "/tmp/d")
        #expect(!DebugGate.enabled(bundleId: dev, environment: ["PATH": "/bin"]))
    }
}
