import Foundation

/// Which preferences travel in a settings backup. A deny list: everything else is a setting, also settings added later.
public enum BackupKeys {
    /// What is not a choice of the person but something the app keeps for itself, and what would give a file or another device a say
    /// over this Mac: who may drive it, where received files land, which drives get unmounted at the next start, and the flag that
    /// makes the next start try to switch sleep back on with an administrator question.
    private static let kept: Set<String> = [
        "updateDismissedVersion", "updateLastChecked", "updateNotifiedVersion", "insertLastDevice", "insertLastKind", "usualFoldersOffered",
        "pointerShareAllowedDevices", "downloadFolderPath", "mountedDrives", "keepAwakeDisabledSleep",
    ]
    private static let keptPrefixes = ["NS", "Apple", "com.apple", "com_apple", "messagesSeen.", "WebKit"]

    public static func isSetting(_ key: String) -> Bool {
        !kept.contains(key) && !keptPrefixes.contains { key.hasPrefix($0) }
    }
}
