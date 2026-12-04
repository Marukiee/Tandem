import Foundation

/// Which links between this Mac and the other devices are cut off because a device is inactive for the whole circle (see `inactive.rs`
/// in the core): the link to an inactive device, and every link while this Mac itself is inactive.
public struct InactiveState: Equatable {
    public var thisMac: Bool
    public var devices: Set<String>

    public init(thisMac: Bool = false, devices: Set<String> = []) {
        self.thisMac = thisMac
        self.devices = devices
    }

    public func cutOff(_ id: String) -> Bool { thisMac || devices.contains(id) }
}

/// What changed between two states, for the devices in the circle now.
public struct InactiveChange: Equatable {
    /// Links cut off just now: what runs over them has to stop, as no `Disconnected` comes (the connection stays).
    public var cut: Set<String>
    /// Links open again.
    public var opened: Set<String>
    /// Devices that themselves became inactive just now, not only because this Mac did: they leave the shared mouse.
    public var newlyInactive: Set<String>

    public init(cut: Set<String> = [], opened: Set<String> = [], newlyInactive: Set<String> = []) {
        self.cut = cut
        self.opened = opened
        self.newlyInactive = newlyInactive
    }
}

public enum InactiveRules {
    public static func change(from old: InactiveState, to new: InactiveState, ids: Set<String>) -> InactiveChange {
        let wasCut = ids.filter(old.cutOff)
        let nowCut = ids.filter(new.cutOff)
        return InactiveChange(
            cut: nowCut.subtracting(wasCut),
            opened: wasCut.subtracting(nowCut),
            newlyInactive: new.devices.intersection(ids).subtracting(old.devices)
        )
    }
}
