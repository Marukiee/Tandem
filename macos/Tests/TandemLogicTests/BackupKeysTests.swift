import Testing
import TandemLogic

@Suite struct BackupKeysTests {
    @Test func accessListsPathsAndRuntimeStateAreNotSettings() {
        for key in ["pointerShareAllowedDevices", "downloadFolderPath", "mountedDrives", "keepAwakeDisabledSleep", "NSWindow Frame x", "messagesSeen.abc"] {
            #expect(!BackupKeys.isSetting(key), "\(key)")
        }
    }

    @Test func ordinaryPreferencesStill() {
        for key in ["deviceName", "keepAwake", "keepAwakeLidClosed", "quickShareEnabled"] {
            #expect(BackupKeys.isSetting(key), "\(key)")
        }
    }
}
