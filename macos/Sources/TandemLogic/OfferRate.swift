import Foundation

/// At most one offer per device in a window of time: a device that offers every few hundred milliseconds would otherwise raise its
/// window and take the focus each time.
public struct OfferRate {
    private var last: [String: Date] = [:]
    public let window: TimeInterval

    public init(window: TimeInterval = 5) { self.window = window }

    /// True when this offer is taken; later ones inside the window are not (and do not push the window on).
    public mutating func take(device: String, at now: Date = Date()) -> Bool {
        if let before = last[device], now.timeIntervalSince(before) < window { return false }
        last[device] = now
        // Devices are few, but old entries have no use after their window.
        if last.count > 64 { last = last.filter { now.timeIntervalSince($0.value) < window } }
        return true
    }
}
