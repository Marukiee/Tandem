import Foundation
import Observation
import TandemCore
import TandemLogic

/// Devices set inactive for the whole circle (see `inactive.rs` in the core), as this Mac sees them. Asked by Mark for a phone he does
/// not use for a while (2026-12-04): nothing goes to it or comes from it, but it can still be rung and set active again.
///
/// The core already stops the traffic. To the rest of the app such a device is one that is away: `EngineModel.refreshDevices` passes the
/// list through `apply`, which shows each link that is cut off as offline. One place, instead of a second check beside every `online` in
/// the app, and a button that would only be refused is grey as it is for a device that is away. What does pass the link (ringing) asks
/// `canRing`, which knows the connection as it really is.
@MainActor
@Observable
final class InactiveLinks {
    static let shared = InactiveLinks()

    private(set) var state = InactiveState()
    /// This Mac itself is inactive: nothing goes to or from any other device.
    var thisMac: Bool { state.thisMac }
    /// Links that are cut off and connected all the same: a device there can still be rung.
    private(set) var connected: Set<String> = []
    /// What the switch of this Mac was set to and the core has not said back yet, so the switch does not jump back meanwhile.
    var thisMacAsked: Bool?

    /// Nothing goes between this Mac and `id`: that device is inactive, or this Mac is.
    func cutOff(_ id: String) -> Bool { state.cutOff(id) }

    /// Ringing passes a link that is cut off, so what counts for it is the connection itself.
    func canRing(_ device: TandemDevice) -> Bool { device.online || connected.contains(device.id) }

    /// The list as the core gave it, with each link that is cut off shown as offline, and what changed since the last time.
    func apply(_ raw: [TandemDevice], thisMacInactive: Bool) -> (devices: [TandemDevice], change: InactiveChange) {
        let new = InactiveState(thisMac: thisMacInactive, devices: Set(raw.filter(\.inactive).map(\.id)))
        let change = InactiveRules.change(from: state, to: new, ids: Set(raw.map(\.id)))
        // Set only when it changed: every view that reads these is redone on a set.
        if state != new { state = new }
        let reachable = Set(raw.filter { $0.online && new.cutOff($0.id) }.map(\.id))
        if connected != reachable { connected = reachable }
        let shown = raw.map { device -> TandemDevice in
            guard new.cutOff(device.id) else { return device }
            var device = device
            device.online = false
            device.ble = false
            return device
        }
        return (shown, change)
    }

    /// What a refusal says when the device on either end is inactive.
    static func refusal(_ name: String) -> String { String(localized: "\(name) is inactive") }
}

extension EngineModel {
    /// Sets a device, or this Mac (`myId`), inactive for the whole circle, or active again. It asks nothing: setting it back is as easy.
    func setInactive(_ id: String, _ inactive: Bool) {
        guard let engine = tandem else { return }
        // Shown at once: the core tells every other device before it answers, and the switch should not jump back meanwhile.
        if id == myId {
            InactiveLinks.shared.thisMacAsked = inactive
        } else if let i = devices.firstIndex(where: { $0.id == id }) {
            devices[i].inactive = inactive
        }
        Task {
            do {
                try await engine.setInactive(id: id, inactive: inactive)
            } catch {
                showToast(error.localizedDescription)
            }
            if id == myId { InactiveLinks.shared.thisMacAsked = nil }
            refreshDevices()
        }
    }

    /// Stops what runs between this Mac and the devices whose link was just cut off. The connection stays, so no `Disconnected` comes
    /// to do it. Nothing of it starts again when the link opens: the sound output is handed back to the Mac (and the phone is no longer
    /// offered as one while it is inactive), and an inactive device leaves the shared mouse.
    func linksChanged(_ change: InactiveChange) {
        for id in change.cut {
            PointerShare.shared.deviceGone(id)
            // Every session with it (it may look at this screen and show an extra one at once), then a question of it that waits.
            for running in ScreenHost.shared.running where running.peer == id { ScreenHost.shared.stop(session: running.id) }
            ScreenHost.shared.stop(peer: id)
            for session in LiveManager.shared.sessions where session.peer == id && session.isRunning { LiveManager.shared.stop(session) }
            if PhoneMicrophone.shared.state.device == id { PhoneMicrophone.shared.stop(tell: false) }
            PhoneSound.shared.stop(device: id)
            if speaker.device == id { stopSpeaker(tellPhone: false) }
            // Before the output goes from the list: chosen, it would keep its name until another output is.
            if speakerDevices.selectedPhone == id { speakerDevices.restoreOutput() }
            CallWindow.shared.drop(device: id)
            injector.sourceDisconnected(id)
            remoteMedia[id] = nil
            watchHeartNow[id] = nil
            bleNearby.remove(id)
        }
        // The arrangement stays when only this Mac is inactive: none of the others is. An inactive device is out of it, and stays out
        // when it is back, until it is turned on again.
        for id in change.newlyInactive { PointerShare.shared.layout[id] = nil }
        if !change.cut.isEmpty { refreshNowPlaying() }
    }
}
