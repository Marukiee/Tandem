import Foundation

/// The bookkeeping of keep awake with the lid closed: what is wished, what was last applied to the system, and whether an apply is
/// running. Only one apply runs at a time; when it ends, the wish is looked at again, so on followed quickly by off can never leave
/// sleep switched off for the whole system.
public struct SleepApply {
    public private(set) var wished = false
    public private(set) var applied: Bool
    public private(set) var running = false
    /// What the running (or last) apply is doing.
    public private(set) var target = false

    public init(applied: Bool) { self.applied = applied }

    /// A new wish. True when the caller must start an apply now (and apply `target`).
    public mutating func wish(_ value: Bool) -> Bool {
        wished = value
        return begin()
    }

    /// The apply ended; `success` is whether the system now is as `target`. True when another apply must start straight away.
    public mutating func finished(success: Bool) -> Bool {
        running = false
        if success { applied = target }
        // A failed apply is not tried again by itself (a refused password would ask for ever); only a changed wish starts another.
        guard wished != target else { return false }
        return begin()
    }

    /// At quit: sleep must be given back when it was switched off, or when an apply is still on its way to doing it.
    public var mustRestoreAtQuit: Bool { applied || running }

    private mutating func begin() -> Bool {
        guard !running, wished != applied else { return false }
        running = true
        target = wished
        return true
    }
}
