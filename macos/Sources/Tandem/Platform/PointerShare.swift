import AppKit
import ApplicationServices
import CoreGraphics
import Observation
import SwiftUI
import TandemCore
import TandemLogic

/// One mouse and keyboard over several computers (see docs/INPUT_SHARING.md). Two roles live here.
///
/// The main computer has the real mouse and keyboard. When the pointer runs into the edge where another computer sits, it goes
/// over: this Mac hides its own pointer, holds it still, swallows what the hands do and sends it to the other computer. When
/// the other computer says the pointer came back, or the release keys are pressed, the pointer returns where it left.
///
/// The controlled computer plays what it is sent, with the pointer coming in at the opposite side, and says when the
/// pointer runs into the edge it came in by.
@MainActor @Observable
final class PointerShare {
    static let shared = PointerShare()

    private static let enabledKey = "pointerShareEnabled"
    private static let allowKey = "pointerShareAllowControl"
    private static let neighboursKey = "pointerShareNeighbours"
    private static let layoutKey = "pointerShareLayout"

    /// Whether this Mac may be the main computer: its pointer goes over the edge to the computers set in Settings.
    var enabled: Bool = UserDefaults.standard.bool(forKey: PointerShare.enabledKey) {
        didSet {
            UserDefaults.standard.set(enabled, forKey: Self.enabledKey)
            if enabled { startTap() } else { stopTap() }
            // Turned on: where the neighbours stand is measured now, so the first push over an edge goes the right way.
            if enabled, !oldValue { SideWatch.shared.mouseTurnedOn() }
        }
    }

    private static let allowedKey = "pointerShareAllowedDevices"

    /// The computers that may use the pointer and keyboard of this Mac, by device id. Nobody until it is turned on here, per
    /// computer. (An earlier version had one switch for all of them: it still counts until the page has been opened.)
    var allowed: Set<String> = Set(UserDefaults.standard.stringArray(forKey: PointerShare.allowedKey) ?? []) {
        didSet {
            UserDefaults.standard.set(Array(allowed), forKey: Self.allowedKey)
            UserDefaults.standard.removeObject(forKey: Self.allowKey)
            // A computer that may use this Mac can drop files on its edge, which go to the Finder window in front: asked now, not mid-drag.
            if allowed.count > oldValue.count { FinderFolder.askAhead() }
            if let controlledBy, !allowed.contains(controlledBy) { endControlled(tell: controlledBy) }
        }
    }

    private var legacyAllowAll: Bool {
        UserDefaults.standard.bool(forKey: Self.allowKey) && UserDefaults.standard.object(forKey: Self.allowedKey) == nil
    }

    func isAllowed(_ device: String) -> Bool { allowed.contains(device) || legacyAllowAll }

    /// Turns the old single switch into a choice per computer, so the page shows what is really the case.
    func materialize(_ devices: [String]) {
        if legacyAllowAll { allowed = Set(devices) }
    }

    /// Where a screen sits next to this Mac: the edge it touches and how far along that edge it starts, in points from the start of the
    /// edge (its top, or its left side). Without the second the screen is in the middle of that side, as far as the sizes are known.
    struct Placement: Codable, Equatable, Hashable {
        var edge: String
        var offset: Int?
    }

    /// The screens that sit next to this one, by device id. Made in the arrangement in Settings.
    var layout: [String: Placement] = PointerShare.loadLayout() {
        didSet {
            if let data = try? JSONEncoder().encode(layout) { UserDefaults.standard.set(data, forKey: Self.layoutKey) }
            for (id, placement) in layout where oldValue[id] == nil && ["left", "right"].contains(placement.edge) {
                SideWatch.shared.placed(id)
            }
        }
    }

    private static func loadLayout() -> [String: Placement] {
        if let data = UserDefaults.standard.data(forKey: layoutKey), let found = try? JSONDecoder().decode([String: Placement].self, from: data) {
            return found
        }
        // Before the arrangement there was a side for each computer.
        let sides = UserDefaults.standard.dictionary(forKey: neighboursKey) as? [String: String] ?? [:]
        return sides.mapValues { Placement(edge: $0, offset: nil) }
    }

    /// The side of this screen where each computer sits.
    var neighbours: [String: String] { layout.filter { !Self.isExtendedScreen($0.key) }.mapValues(\.edge) }

    /// A device that shows an extra screen of this Mac right now: that screen is where the pointer goes on that side, a part of this
    /// Mac, so the device is no neighbour of the shared pointer until the extra screen ends.
    static func isExtendedScreen(_ id: String) -> Bool {
        ScreenHost.shared.isExtending(to: id)
    }

    /// How big the screens of the other computers are, as they said (in the units of their own pointer). The last size each one said is
    /// kept in the data folder, so the arrangement and the edges are right after a restart and while that computer is away.
    private(set) var sizes: [String: CGSize] = PointerShare.remembered.sizes.mapValues { CGSize(width: $0.width, height: $0.height) }

    private static var remembered = RememberedSizes.load(from: sizesFile)
    private static var sizesFile: URL { AppIdentity.dataDirectory().appendingPathComponent("pointer-sizes.json") }

    /// For the debug window of the arrangement: sizes of made up computers. Not kept, so they never take the place of real ones.
    func debugSizes(_ made: [String: CGSize]) { sizes = made }

    private func heardSize(_ device: String, width: Double, height: Double) {
        sizes[device] = CGSize(width: width, height: height)
        if Self.remembered.heard(device, width: width, height: height) { Self.remembered.save(to: Self.sizesFile) }
    }

    /// The devices in the circle now: a size of one that left it is forgotten.
    func circleChanged(_ ids: Set<String>) {
        guard Self.remembered.keep(only: ids) else { return }
        Self.remembered.save(to: Self.sizesFile)
        sizes = sizes.filter { ids.contains($0.key) }
    }

    /// The size of all the screens of this Mac together, in points: what the edges and the arrangement are measured in.
    var mainSize: CGSize { screens.size }

    /// The number of points a screen is along the edge it touches. Not known: as long as this screen is.
    private func length(of device: String, edge: String) -> Int {
        let size = sizes[device] ?? mainSize
        return Int(edge == "left" || edge == "right" ? size.height : size.width)
    }

    /// The offset of a screen, worked out when it has none: in the middle of the side.
    func offset(of device: String) -> Int {
        guard let placement = layout[device] else { return 0 }
        if let offset = placement.offset { return offset }
        let main = Int(placement.edge == "left" || placement.edge == "right" ? mainSize.height : mainSize.width)
        return (main - length(of: device, edge: placement.edge)) / 2
    }

    private func tandemPlacement(_ device: String) -> TandemPlacement? {
        guard let placement = layout[device] else { return nil }
        return TandemPlacement(edge: tandemEdge(placement.edge), offset: Int32(offset(of: device)))
    }

    /// The computers next to this screen that are there to go to now, as the arithmetic of the core wants them. With `offline`, the ones
    /// that are away instead. A link that is cut off is neither: it looks away, but trying to reach it again would only be refused.
    private func reachable(offline: Bool = false) -> [TandemNeighbour] {
        layout.keys.compactMap { id in
            guard let device = model.device(id), device.online != offline, !InactiveLinks.shared.cutOff(id), !declined(id), !Self.isExtendedScreen(id),
                  let placement = tandemPlacement(id) else { return nil }
            let size = sizes[id] ?? mainSize
            return TandemNeighbour(id: id, placement: placement, width: Int32(size.width), height: Int32(size.height))
        }
    }

    /// Computers that said they cannot take the pointer now (locked, asleep, not allowed, no permission), or gave it straight back. The
    /// edge towards one is a plain wall until it says it can: no jump over and no message. Only for a computer that keeps saying how it
    /// is (the capability `pointer.ready`); one that does not is tried as before.
    @ObservationIgnored private var unready: Set<String> = []
    /// A drag (a photo, a file, text) that went over with the pointer and has not been let go yet. While the button is down it stays over there,
    /// and it does not go over a second time.
    @ObservationIgnored private var carriedDrag = false
    /// Reads and sends what a drag carried over the edge. Called off when the pointer comes back with the drag still held.
    @ObservationIgnored private var carryTask: Task<Void, Never>?
    /// When a device that did not take the pointer was last asked to open the setting it misses.
    @ObservationIgnored private var openedSettingsAt: [String: Date] = [:]
    /// When a device last handed the pointer straight back.
    @ObservationIgnored private var bouncedAt: [String: Date] = [:]
    /// When the person was last told why the pointer stays at an edge.
    @ObservationIgnored private var wallToldAt: [String: Date] = [:]
    /// What is left of the scrolling after whole points went over.
    @ObservationIgnored private var scrollCarry = ScrollCarry()
    /// When a push towards a device that is away last had Tandem try it again.
    @ObservationIgnored private var reconnectedAt = Date.distantPast

    private func refusesPointer(_ id: String) -> Bool {
        model.device(id)?.features.contains { $0.id == "pointer" && !$0.ready } ?? false
    }

    /// The pointer was pushed against an edge where a device sits that does not take it: why, now and then.
    private func tellWall(edge: String) {
        guard let id = layout.first(where: { $0.value.edge == edge && refusesPointer($0.key) })?.key,
              let missing = model.device(id)?.features.first(where: { $0.id == "pointer" && !$0.ready }),
              Date().timeIntervalSince(wallToldAt[id] ?? .distantPast) > 30
        else { return }
        wallToldAt[id] = Date()
        FloatingToast.show(missing.why, symbol: "cursorarrow.slash")
    }

    private func declined(_ id: String) -> Bool {
        // A device that says it does not take a computer's mouse now (a phone with the switch off) is a wall, without trying.
        if refusesPointer(id) { return true }
        // One that handed the pointer straight back is left alone for a while, so pushing the edge again does not bounce it each time.
        if let at = bouncedAt[id], Date().timeIntervalSince(at) < 20 { return true }
        guard unready.contains(id) else { return false }
        // A computer that went away starts again from nothing when it is back.
        guard let device = model.device(id), device.online else {
            unready.remove(id)
            return false
        }
        return device.caps.contains("pointer.ready")
    }

    /// The computer that has the pointer now, and the side of this screen it went out by.
    private(set) var remote: (device: String, edge: String)?
    /// The computer that is using this Mac now, and the side it came in by.
    private(set) var controlledBy: String?

    @ObservationIgnored private var tap: CFMachPort?
    @ObservationIgnored private var source: CFRunLoopSource?
    @ObservationIgnored private var savedLocation = CGPoint.zero
    @ObservationIgnored private var enteredBy = "left"
    @ObservationIgnored private var heldModifiers: Set<CGKeyCode> = []
    /// How far the pointer has gone over there, in the pixels this Mac sent, counted from the place it came in: negative once it
    /// went back past that place. Only a way out for a computer that never says the pointer came back (see `forward`).
    @ObservationIgnored private var travelled: Double = 0
    /// Where the pointer is on the other screen, once that computer has said how big its screen is (see `RemoteTracker`).
    @ObservationIgnored private var remoteTracker: RemoteTracker?
    @ObservationIgnored private var enterAlong: Double = 0.5
    /// When the computer that has the pointer last answered. A link that goes quiet gives the pointer back (see `watch`).
    @ObservationIgnored private var heardAt = Date()
    /// When the pointer went over, so a computer that hands it straight back can be told apart from one that was used.
    @ObservationIgnored private var wentOverAt = Date.distantPast
    @ObservationIgnored private var watchTask: Task<Void, Never>?
    /// The buttons held down while the pointer is over there, so they are let go over there when the pointer comes home.
    @ObservationIgnored private var heldButtons: Set<UInt8> = []
    /// A drag of files or text was carried over the edge: the drag on this Mac is ended when the button comes up.
    @ObservationIgnored private var carrying = false
    /// The state of the drag pasteboard when the last drag ended, so a drag that carries something is told from one that does not.
    @ObservationIgnored private var lastDragCount = NSPasteboard(name: .drag).changeCount
    /// The same for the computer that uses this Mac: when it last said something, and whether its left button is down.
    @ObservationIgnored private var controllerHeardAt = Date()
    @ObservationIgnored private var controllerLeftDown = false
    /// The drag pasteboard when that left button went down: a drag started by that press has changed it since.
    @ObservationIgnored private var controllerPressCount = 0
    /// A drag of files is going along to that computer: what it still sends is not played here any more.
    @ObservationIgnored private var handingOver = false
    @ObservationIgnored private var controllerWatch: Task<Void, Never>?

    private var model: EngineModel { EngineModel.shared }

    /// Whether this computer shares its pointer with that device now, either way round or by the setup in Settings.
    func isPeer(_ device: String) -> Bool {
        remote?.device == device || controlledBy == device || neighbours[device] != nil
    }

    func start() {
        if enabled { startTap() }
        startReadiness()
        // The other computers draw this Mac's screens in their arrangement, so they are told when the screens change.
        NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.announceToAll() }
        }
    }

    // MARK: The screen

    /// The area of all screens together, in the coordinates of the events (the top left is the origin).
    private var screens: CGRect {
        var ids = [CGDirectDisplayID](repeating: 0, count: 8)
        var count: UInt32 = 0
        guard CGGetActiveDisplayList(8, &ids, &count) == .success, count > 0 else { return CGDisplayBounds(CGMainDisplayID()) }
        let active = ids.prefix(Int(count))
        let real = active.filter { !VirtualDisplay.isTandem($0) }.map { CGDisplayBounds($0) }.reduce(CGRect.null) { $0.union($1) }
        guard !real.isNull else { return active.map { CGDisplayBounds($0) }.reduce(CGRect.null) { $0.union($1) } }
        // An extra screen of another device makes the area wider, not taller: a phone that stands upright beside this Mac would otherwise
        // stretch the left and right edges far below the screens that are really there, and a pointer that comes in along them would land
        // where no screen is.
        return active.filter { VirtualDisplay.isTandem($0) }.map { CGDisplayBounds($0) }.reduce(real) { area, made in
            area.union(CGRect(x: made.minX, y: area.minY, width: made.width, height: area.height))
        }
    }

    /// The pointer is at the top or the bottom of the screen it is on, not only on that line of the area: an extra screen that stands upright
    /// reaches below the area, and halfway down it is no edge.
    private func atOwnEdge(_ at: CGPoint, bottom: Bool) -> Bool {
        var ids = [CGDirectDisplayID](repeating: 0, count: 8)
        var count: UInt32 = 0
        guard CGGetDisplaysWithPoint(at, 8, &ids, &count) == .success, count > 0 else { return true }
        let bounds = CGDisplayBounds(ids[0])
        return bottom ? at.y >= bounds.maxY - 1 : at.y <= bounds.minY
    }

    private func opposite(_ edge: String) -> String {
        switch edge {
        case "left": "right"
        case "right": "left"
        case "top": "bottom"
        default: "top"
        }
    }

    static func edge(_ name: String) -> TandemEdge {
        switch name {
        case "left": .left
        case "right": .right
        case "top": .top
        default: .bottom
        }
    }

    static func name(of edge: TandemEdge) -> String {
        switch edge {
        case .left: "left"
        case .right: "right"
        case .top: "top"
        case .bottom: "bottom"
        }
    }

    private func tandemEdge(_ edge: String) -> TandemEdge { Self.edge(edge) }

    private func edgeName(_ edge: TandemEdge) -> String { Self.name(of: edge) }

    /// A place on `edge` of the screens, `position` points along that side from its start.
    private func point(on edge: String, position: CGFloat) -> CGPoint {
        let area = screens
        switch edge {
        case "left": return CGPoint(x: area.minX, y: area.minY + min(max(position, 0), area.height - 1))
        case "right": return CGPoint(x: area.maxX - 1, y: area.minY + min(max(position, 0), area.height - 1))
        case "top": return CGPoint(x: area.minX + min(max(position, 0), area.width - 1), y: area.minY)
        default: return CGPoint(x: area.minX + min(max(position, 0), area.width - 1), y: area.maxY - 1)
        }
    }

    /// A place on `edge` of the screens, `along` of the way down that side.
    private func point(on edge: String, along: CGFloat) -> CGPoint {
        let area = screens
        let along = min(max(along, 0), 1)
        switch edge {
        case "left": return CGPoint(x: area.minX, y: area.minY + along * (area.height - 1))
        case "right": return CGPoint(x: area.maxX - 1, y: area.minY + along * (area.height - 1))
        case "top": return CGPoint(x: area.minX + along * (area.width - 1), y: area.minY)
        default: return CGPoint(x: area.minX + along * (area.width - 1), y: area.maxY - 1)
        }
    }

    // MARK: The event tap (the main computer)

    private func startTap() {
        guard tap == nil, AXIsProcessTrusted() else {
            if !AXIsProcessTrusted() { model.injector.onPermissionNeeded?() }
            return
        }
        let types: [CGEventType] = [
            .mouseMoved, .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp, .rightMouseDragged,
            .otherMouseDown, .otherMouseUp, .otherMouseDragged, .scrollWheel, .keyDown, .keyUp, .flagsChanged,
        ]
        let mask = types.reduce(CGEventMask(0)) { $0 | (CGEventMask(1) << $1.rawValue) }
        let callback: CGEventTapCallBack = { _, type, event, _ in
            // The tap sits on the main run loop, so this is the main thread.
            let started = CACurrentMediaTime()
            let swallow = MainActor.assumeIsolated { PointerShare.shared.see(type, event) }
            MainActor.assumeIsolated { PointerShare.shared.measure(CACurrentMediaTime() - started, event: event) }
            return swallow ? nil : Unmanaged.passUnretained(event)
        }
        guard let created = CGEvent.tapCreate(tap: .cghidEventTap, place: .headInsertEventTap, options: .defaultTap, eventsOfInterest: mask, callback: callback, userInfo: nil) else { return }
        tap = created
        let runLoopSource = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, created, 0)
        source = runLoopSource
        CFRunLoopAddSource(CFRunLoopGetMain(), runLoopSource, .commonModes)
        CGEvent.tapEnable(tap: created, enable: true)
    }

    private func stopTap() {
        if remote != nil { comeBack(along: nil) }
        if let tap { CGEvent.tapEnable(tap: tap, enable: false) }
        if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
        tap = nil
        source = nil
    }

    @ObservationIgnored private var slowLoggedAt = Date.distantPast
    @ObservationIgnored private var measured = 0

    /// The whole mouse of this Mac waits for this tap, which runs on the main thread of Tandem (R-D17). Slow events are written to the
    /// pointer log, at most every few seconds: how long the callback took, and, for one event in 20, how long it waited before it got
    /// here (the main thread busy with something else).
    fileprivate func measure(_ took: CFTimeInterval, event: CGEvent) {
        measured += 1
        var waited = 0.0
        if measured % 20 == 0, let stamp = NSEvent(cgEvent: event)?.timestamp {
            waited = ProcessInfo.processInfo.systemUptime - stamp
        }
        guard took > 0.008 || (waited > 0.03 && waited < 10), Date().timeIntervalSince(slowLoggedAt) > 5 else { return }
        slowLoggedAt = Date()
        PointerLog.write(String(format: "slow mouse event: %.1f ms in the tap, waited %.1f ms before it", took * 1000, waited * 1000))
    }

    /// When the pointer last came over from each computer: that one started using this Mac, or this Mac's own pointer came back from it.
    @ObservationIgnored private var arrivedAt: [String: Date] = [:]

    func sinceArrival(from device: String) -> TimeInterval? {
        arrivedAt[device].map { Date().timeIntervalSince($0) }
    }

    /// What the hands did. True when the event is for the other computer and has to go no further here.
    fileprivate func see(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
            return false
        }
        guard enabled else { return false }
        guard let remote else { return watchEdges(type, event) }
        return forward(type, event, to: remote.device)
    }

    /// The pointer on this screen: does it run into an edge where a computer sits?
    private func watchEdges(_ type: CGEventType, _ event: CGEvent) -> Bool {
        if type == .leftMouseUp {
            lastDragCount = NSPasteboard(name: .drag).changeCount
            return false
        }
        // Also while a button is down, but only with something in the drag: a photo, a file or selected text runs into the edge too,
        // and that is when it has to go over. Resizing a window or selecting text against the edge does not.
        let dragged = type == .leftMouseDragged
        guard type == .mouseMoved || dragged, !neighbours.isEmpty else { return false }
        let at = event.location
        let dx = event.getDoubleValueField(.mouseEventDeltaX)
        let dy = event.getDoubleValueField(.mouseEventDeltaY)
        let area = screens
        // The edges that the pointer is pushing against (two at a corner), and where along each.
        var pushes: [(edge: String, position: Int)] = []
        if at.x >= area.maxX - 1 && dx > 0 { pushes.append(("right", Int(at.y - area.minY))) }
        if at.x <= area.minX && dx < 0 { pushes.append(("left", Int(at.y - area.minY))) }
        if at.y <= area.minY && dy < 0 && atOwnEdge(at, bottom: false) { pushes.append(("top", Int(at.x - area.minX))) }
        if at.y >= area.maxY - 1 && dy > 0 && atOwnEdge(at, bottom: true) { pushes.append(("bottom", Int(at.x - area.minX))) }
        guard !pushes.isEmpty else { return false }
        let list = reachable()
        for push in pushes {
            // Only where a screen really is next to this one: along the rest of the edge there is a wall.
            guard let crossing = layoutCross(edge: tandemEdge(push.edge), position: Int32(push.position), list: list) else {
                tellWall(edge: push.edge)
                reconnectAway(edge: push.edge, position: push.position)
                SideWatch.shared.pushed(edge: push.edge, position: push.position, amount: abs(dx), list: list)
                continue
            }
            // Only the types are looked at here, inside the tap: reading the contents waits for the crossing (see `goOver`).
            if dragged, NSPasteboard(name: .drag).changeCount == lastDragCount || DragReading.kind() == nil { continue }
            goOver(to: crossing.id, edge: push.edge, along: CGFloat(crossing.along))
            return true
        }
        return false
    }

    /// The pointer pushes where a device sits that is away (a phone whose screen went off, a laptop that just woke). Tandem would try it
    /// again only after its wait between tries; this tries all of them now, without a word, so the next push goes over once it is back.
    private func reconnectAway(edge: String, position: Int) {
        guard Date().timeIntervalSince(reconnectedAt) > 3,
              layoutCross(edge: tandemEdge(edge), position: Int32(position), list: reachable(offline: true)) != nil
        else { return }
        reconnectedAt = Date()
        PointerLog.write("pushes towards a device that is away: trying it again")
        // Not `networkChanged`: that asks every connection that works whether it still does, and this runs every few seconds
        // while the pointer sits at the edge (63 to 77 pings in 5 minutes, R-V15).
        model.tandem?.tryAwayNow()
    }

    private func goOver(to device: String, edge: String, along: CGFloat) {
        guard let engine = model.tandem else { return }
        savedLocation = CGEvent(source: nil)?.location ?? .zero
        remote = (device, edge)
        heldModifiers = []
        heldButtons = []
        travelled = 0
        remoteTracker = nil
        enterAlong = Double(along)
        heardAt = Date()
        wentOverAt = Date()
        // The size of that screen is known from before: the pointer is followed over there from the first movement.
        if let size = sizes[device] {
            remoteTracker = RemoteTracker(width: Double(size.width), height: Double(size.height), edge: edge, along: Double(along))
        }
        // A drag in progress (a photo, a file, selected text) goes over with the pointer. Its kind is known from the types; what it holds
        // is read after this event, outside the tap.
        let dragging = NSEvent.pressedMouseButtons & 1 != 0
        let kind = dragging ? DragReading.kind() : nil
        carrying = kind != nil
        carriedDrag = carrying
        if carrying { lastDragCount = NSPasteboard(name: .drag).changeCount }
        PointerLog.write("goes over to \(model.device(device)?.name ?? device) by \(edge), carrying: \(kind.map { "\($0)" } ?? "nothing")")
        CGAssociateMouseAndMouseCursorPosition(0)
        CursorHider.hide()
        watch(device)
        // After the event that crossed: whether a check is due asks the sound system, which is no work for the tap.
        Task { @MainActor in SideWatch.shared.pointerWentOver(device) }
        let name = model.device(device)?.name ?? String(localized: "another computer")
        let crossed = Date()
        carryTask?.cancel()
        carryTask = Task { @MainActor [weak self] in
            try? await engine.sendPointerShare(target: device, msg: .enter(edge: Self.edge(edge), along: Float(along)))
            guard let kind else {
                // Only once the pointer stayed over there: a device that hands it straight back (see `.leave`) showed the pill for a
                // moment, as if the pointer had gone, every time the edge was pushed.
                try? await Task.sleep(for: .milliseconds(350))
                guard self?.remote?.device == device else { return }
                PointerAwayPill.show(device: name)
                return
            }
            // After the pointer, so the other computer takes it in first and knows these come from the person at the mouse.
            try? await Task.sleep(for: .milliseconds(250))
            let carried = await DragReading.read(kind)
            // Back with the button still down: the drag goes on on this Mac, so nothing goes to the other computer as well.
            guard !Task.isCancelled else {
                PointerLog.write("the drag came back before it was sent: it goes on here")
                return
            }
            var sent = false
            switch carried {
            case let .files(urls)?: sent = await EngineModel.shared.send(urls: urls, to: [device], origin: .drag)?.value ?? false
            case let .text(text)?: sent = (try? await engine.sendPointerShare(target: device, msg: .carry(text: text))) != nil
            case nil: PointerLog.write("the drag held nothing that could be read")
            }
            guard let self else { return }
            // The drag here ends only now that the offer is out: had sending failed, it would have been gone already (R-D18). When it did
            // not go out, the drag stays and ends where the pointer comes back or the button is let go.
            if self.carrying {
                if sent { self.endLocalDrag() } else { PointerLog.write("the drag was not sent: it stays here") }
            }
            let wait = 0.35 - Date().timeIntervalSince(crossed)
            if wait > 0 { try? await Task.sleep(for: .milliseconds(Int(wait * 1000))) }
            guard self.remote?.device == device else { return }
            PointerAwayPill.show(device: name, carrying: carried.map(self.chip))
        }
    }

    /// The chip in the pill for what is carried: a picture or the icon of the file, and its name.
    private func chip(_ dragged: DragReading.Carried) -> PointerAwayPill.Carried {
        switch dragged {
        case let .files(urls):
            let first = urls[0]
            let isImage = ["png", "jpg", "jpeg", "heic", "gif", "webp", "tiff"].contains(first.pathExtension.lowercased())
            let image = (isImage ? NSImage(contentsOf: first) : nil) ?? NSWorkspace.shared.icon(forFile: first.path)
            let title = urls.count == 1 ? first.lastPathComponent : String(localized: "\(urls.count) files")
            return PointerAwayPill.Carried(title: title, symbol: "doc", image: image)
        case let .text(text):
            let line = text.split(whereSeparator: \.isNewline).first.map(String.init) ?? text
            return PointerAwayPill.Carried(title: line.count > 48 ? String(line.prefix(48)) + "..." : line, symbol: "text.quote", image: nil)
        }
    }

    /// Asks the computer that has the pointer every half second whether it is still there. When it says nothing for two seconds (its
    /// lid was closed, the network went) the pointer comes home at once, so this Mac can be used without waiting for a connection to
    /// time out.
    private func watch(_ device: String) {
        watchTask?.cancel()
        watchTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, let remote = self.remote, remote.device == device else { return }
                if self.model.device(device)?.online != true {
                    self.lost(device)
                    return
                }
                // Only a computer whose Tandem answers pings can be judged by its silence; an older one never says anything.
                guard self.model.device(device)?.caps.contains("pointer.ping") == true else { continue }
                if Date().timeIntervalSince(self.heardAt) > 2.0 {
                    self.lost(device)
                    return
                }
                try? await self.model.tandem?.sendPointerShare(target: device, msg: .ping)
            }
        }
    }

    private func lost(_ device: String) {
        guard remote?.device == device else { return }
        let name = model.device(device)?.name ?? String(localized: "the other computer")
        Task { try? await model.tandem?.sendPointerShare(target: device, msg: .release) }
        comeBack(along: nil)
        FloatingToast.show(String(localized: "The connection to \(name) was lost, so the pointer is back"), symbol: "cursorarrow.motionlines")
    }

    /// The pointer returns to this Mac, at the place it left by or, when the other computer says where it came from, there.
    private func comeBack(along: CGFloat?) {
        guard let remote else { return }
        // Where the pointer comes back: along the edge of this Mac, at the place the two screens share.
        let target = along.map { fraction -> CGPoint in
            guard let placement = tandemPlacement(remote.device) else { return point(on: remote.edge, along: fraction) }
            let size = sizes[remote.device] ?? mainSize
            let main = Int32(remote.edge == "left" || remote.edge == "right" ? mainSize.height : mainSize.width)
            let position = layoutBack(mainLen: main, placement: placement, width: Int32(size.width), height: Int32(size.height), along: Float(fraction))
            return point(on: remote.edge, position: CGFloat(position))
        } ?? savedLocation
        PointerLog.write("comes back from \(model.device(remote.device)?.name ?? remote.device), button down: \(NSEvent.pressedMouseButtons & 1 != 0), carried drag: \(carriedDrag)")
        if carriedDrag { lastDragCount = NSPasteboard(name: .drag).changeCount }
        arrivedAt[remote.device] = Date()
        self.remote = nil
        watchTask?.cancel()
        watchTask = nil
        remoteTracker = nil
        // Without this the system ignores the mouse for a quarter of a second after the pointer is put back.
        CGEventSource(stateID: .combinedSessionState)?.localEventsSuppressionInterval = 0
        CGWarpMouseCursorPosition(target)
        CGAssociateMouseAndMouseCursorPosition(1)
        CursorHider.show()
        PointerAwayPill.hide()
        // Back before what it carried was sent: with the button still down the drag simply goes on here and is not sent; let go, it is
        // ended here and sent.
        if carrying {
            if NSEvent.pressedMouseButtons & 1 == 0 { endLocalDrag() } else { carryTask?.cancel() }
        }
        carrying = false
        carriedDrag = false
        heldButtons = []
    }

    /// A drag that was carried over the edge ends over there, so the drag on this Mac is ended too: Escape cancels it, and the
    /// mouse button is let go where the pointer sits.
    private func endLocalDrag() {
        carrying = false
        let source = CGEventSource(stateID: .hidSystemState)
        for down in [true, false] {
            CGEvent(keyboardEventSource: source, virtualKey: Self.escape, keyDown: down)?.post(tap: .cgSessionEventTap)
        }
        let at = CGEvent(source: nil)?.location ?? savedLocation
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(60))
            CGEvent(mouseEventSource: source, mouseType: .leftMouseUp, mouseCursorPosition: at, mouseButton: .left)?.post(tap: .cgSessionEventTap)
        }
    }

    private static let escape: CGKeyCode = 53
    /// How far back past the place it came in the pointer goes before this Mac takes it back by itself, in pixels.
    private static let wayOut = 400.0

    private func forward(_ type: CGEventType, _ event: CGEvent, to device: String) -> Bool {
        guard let engine = model.tandem else { comeBack(along: nil); return false }
        func send(_ input: TandemInput) { Task { try? await engine.sendInput(target: device, input: input) } }
        switch type {
        case .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            let dx = event.getIntegerValueField(.mouseEventDeltaX)
            let dy = event.getIntegerValueField(.mouseEventDeltaY)
            if dx != 0 || dy != 0 { send(.pointer(dx: Int16(clamping: dx), dy: Int16(clamping: dy))) }
            // The other computer says when the pointer runs into the edge it came in by. One that cannot (it does not move the
            // pointer, or never answers) would keep it for good, so this Mac follows the pointer over there by counting, and takes it
            // home when it has gone back out. A drag with the left button down over there stays: that computer catches it at the edge.
            var homeward = false
            if remoteTracker != nil {
                homeward = remoteTracker!.moved(dx: Double(dx), dy: Double(dy))
            } else if let edge = remote?.edge {
                switch edge {
                case "right": travelled += Double(dx)
                case "left": travelled -= Double(dx)
                case "bottom": travelled += Double(dy)
                default: travelled -= Double(dy)
                }
                // Without the size of the other screen the count can run far ahead of the real pointer, so it is kept in check.
                travelled = min(travelled, Self.wayOut * 4)
                homeward = travelled < -Self.wayOut
            }
            if homeward, !heldButtons.contains(0), !(carriedDrag && NSEvent.pressedMouseButtons & 1 != 0) {
                Task { try? await engine.sendPointerShare(target: device, msg: .release) }
                comeBack(along: nil)
                return true
            }
        case .leftMouseDown:
            heldButtons.insert(0)
            send(.button(button: 0, down: true))
        case .leftMouseUp:
            heldButtons.remove(0)
            send(.button(button: 0, down: false))
            if carriedDrag {
                // `carrying` stays: the drag on this Mac is ended once what it holds is sent (see `goOver`).
                carriedDrag = false
                lastDragCount = NSPasteboard(name: .drag).changeCount
                PointerLog.write("the carried drag was let go over there")
                PointerAwayPill.dropped()
            }
        case .rightMouseDown:
            heldButtons.insert(1)
            send(.button(button: 1, down: true))
        case .rightMouseUp:
            heldButtons.remove(1)
            send(.button(button: 1, down: false))
        case .otherMouseDown:
            heldButtons.insert(2)
            send(.button(button: 2, down: true))
        case .otherMouseUp:
            heldButtons.remove(2)
            send(.button(button: 2, down: false))
        case .scrollWheel:
            if let scrolled = NSEvent(cgEvent: event), let (dx, dy) = scrollCarry.take(scrolled) { send(.scroll(dx: dx, dy: dy)) }
        case .keyDown, .keyUp:
            let code = CGKeyCode(event.getIntegerValueField(.keyboardEventKeycode))
            let down = type == .keyDown
            let flags = event.flags
            // The way back: the three modifiers with Escape.
            if down, code == Self.escape, flags.contains(.maskControl), flags.contains(.maskAlternate), flags.contains(.maskCommand) {
                Task { try? await engine.sendPointerShare(target: device, msg: .release) }
                comeBack(along: nil)
                return true
            }
            send(.key(code: UInt16(code), down: down, mods: mods(from: flags)))
        case .flagsChanged:
            let code = CGKeyCode(event.getIntegerValueField(.keyboardEventKeycode))
            let down = isDown(modifier: code, flags: event.flags)
            send(.key(code: UInt16(code), down: down, mods: mods(from: event.flags)))
        default:
            break
        }
        return true
    }

    private func mods(from flags: CGEventFlags) -> UInt8 {
        var out: UInt8 = 0
        if flags.contains(.maskShift) { out |= 1 }
        if flags.contains(.maskControl) { out |= 2 }
        if flags.contains(.maskAlternate) { out |= 4 }
        if flags.contains(.maskCommand) { out |= 8 }
        return out
    }

    /// A modifier key reports only that the flags changed; whether it went down is whether its flag is set now.
    private func isDown(modifier code: CGKeyCode, flags: CGEventFlags) -> Bool {
        switch code {
        case 54, 55: flags.contains(.maskCommand)
        case 56, 60: flags.contains(.maskShift)
        case 58, 61: flags.contains(.maskAlternate)
        case 59, 62: flags.contains(.maskControl)
        case 57: flags.contains(.maskAlphaShift)
        default: false
        }
    }

    // MARK: What the other computer says

    /// A message about the pointer from another computer.
    func received(_ message: TandemPointerShare, from device: String) {
        if remote?.device == device { heardAt = Date() }
        if controlledBy == device { controllerHeardAt = Date() }
        switch message {
        case let .enter(edge, along):
            // Not while this Mac's own pointer is over there: a computer that is used from here cannot also use this one.
            guard isAllowed(device), remote == nil, controlledBy == nil || controlledBy == device, model.tandem != nil else {
                PointerLog.write("\(model.device(device)?.name ?? device) wants this Mac: handed back (allowed: \(isAllowed(device)), own pointer away: \(remote != nil), used by: \(controlledBy ?? "nobody"))")
                // Not allowed: the pointer is handed straight back.
                Task { try? await model.tandem?.sendPointerShare(target: device, msg: .leave(along: along)) }
                return
            }
            controlledBy = device
            arrivedAt[device] = Date()
            enteredBy = opposite(edgeName(edge))
            controllerHeardAt = Date()
            controllerLeftDown = false
            watchController(device)
            CGWarpMouseCursorPosition(point(on: enteredBy, along: CGFloat(along)))
        case let .leave(along):
            if remote?.device == device {
                // Back at once: that computer did not take it. One that says how it is (`pointer.ready`) is left alone until it says it can
                // take the pointer; for one that does not, say why it may be, or the pointer just bounces and nothing explains it.
                // A pointer that comes back with the button held carries a drag that was handed back over the edge, not a refusal.
                let gaveBack = Date().timeIntervalSince(wentOverAt) < 1.5 && NSEvent.pressedMouseButtons & 1 == 0
                PointerLog.write("\(model.device(device)?.name ?? device) says the pointer is back (after \(String(format: "%.1f", Date().timeIntervalSince(wentOverAt))) s)")
                comeBack(along: CGFloat(along))
                if gaveBack {
                    bouncedAt[device] = Date()
                    if model.device(device)?.caps.contains("pointer.ready") == true {
                        unready.insert(device)
                    } else if let missing = model.device(device)?.features.first(where: { $0.id == "pointer" && !$0.ready }) {
                        // The device says what is off (a phone: the switch for a computer's mouse, or its accessibility service).
                        FloatingToast.show(missing.why, symbol: "cursorarrow.slash")
                        // The page opens on that device once in a while, not at every push against the edge.
                        if let page = missing.page, Date().timeIntervalSince(openedSettingsAt[device] ?? .distantPast) > 600 {
                            openedSettingsAt[device] = Date()
                            model.openSettings(on: device, page: page)
                        }
                    } else {
                        let name = model.device(device)?.name ?? String(localized: "The other computer")
                        FloatingToast.show(String(localized: "\(name) did not take the pointer. It may be locked or asleep, or not allowed to be used from this Mac."), symbol: "lock.fill")
                    }
                }
            }
        case .release:
            let usedByIt = controlledBy == device
            if remote?.device == device { comeBack(along: nil) }
            if usedByIt { endControlled(tell: nil) }
            // From a computer that is not using this Mac it says that it cannot take a pointer now (from one that is, it is taking it back).
            if !usedByIt, model.device(device)?.caps.contains("pointer.ready") == true { unready.insert(device) }
        case .ping:
            Task { try? await model.tandem?.sendPointerShare(target: device, msg: .pong) }
        case .pong:
            break
        case let .size(width, height):
            heardSize(device, width: Double(width), height: Double(height))
            // Said without the pointer being there: that computer can take it now.
            unready.remove(device)
            // The other computer says how big its screen is: from here this Mac follows the pointer over there.
            // Only right after the pointer went over: the same news now and then later (that computer says it can take a pointer) must not
            // put the count of where the pointer is back at the place it came in.
            if let remote, remote.device == device, Date().timeIntervalSince(wentOverAt) < 2.5 {
                remoteTracker = RemoteTracker(width: Double(width), height: Double(height), edge: remote.edge, along: enterAlong)
            }
        case .carry:
            // Only a Mac or a PC at the mouse sends this, and then to a computer that has its own way of putting text where it is dropped.
            break
        }
    }

    /// A computer that uses this Mac and then goes quiet (its lid closed, the network went) is let go of, with whatever it held.
    private func watchController(_ device: String) {
        controllerWatch?.cancel()
        controllerWatch = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                guard let self, self.controlledBy == device else { return }
                if Date().timeIntervalSince(self.controllerHeardAt) > 3.5 {
                    self.endControlled(tell: nil)
                    return
                }
            }
        }
    }

    /// Input that came from the computer that has the pointer now. True when it was dealt with here.
    func controlled(_ input: TandemInput, from device: String) -> Bool {
        guard controlledBy == device else { return false }
        controllerHeardAt = Date()
        if handingOver { return true }
        // Files carried under the pointer: a press puts them down where it is, Escape sends them to the folder (see `DragCarrier`).
        switch input {
        case let .button(button, down) where button == 0 && down: DragCarrier.shared.beforePress(from: device)
        case let .click(button, _) where button == 0: DragCarrier.shared.beforePress(from: device)
        case let .key(code, down, _) where code == 0x29 && down: DragCarrier.shared.cancel(from: device)
        default: break
        }
        model.injector.handleShared(input, from: device)
        if case let .button(button, down) = input, button == 0 {
            controllerLeftDown = down
            if down { controllerPressCount = NSPasteboard(name: .drag).changeCount }
        }
        if case let .pointer(dx, dy) = input, let at = CGEvent(source: nil)?.location {
            let area = screens
            let leaving: Bool
            switch enteredBy {
            case "left": leaving = at.x <= area.minX && dx < 0
            case "right": leaving = at.x >= area.maxX - 1 && dx > 0
            case "top": leaving = at.y <= area.minY && dy < 0 && atOwnEdge(at, bottom: false)
            default: leaving = at.y >= area.maxY - 1 && dy > 0 && atOwnEdge(at, bottom: true)
            }
            if leaving {
                let along: CGFloat = (enteredBy == "left" || enteredBy == "right")
                    ? (at.y - area.minY) / max(area.height - 1, 1)
                    : (at.x - area.minX) / max(area.width - 1, 1)
                let fraction = Float(min(max(along, 0), 1))
                // Files dragged into the edge go along to that computer, as when the pointer of this Mac carries them over: the drag
                // here is called off first, so nothing is dropped at the edge. Anything else held (a window, a selection) is let go.
                if controllerLeftDown, NSPasteboard(name: .drag).changeCount != controllerPressCount, case let urls = DragReading.files(), !urls.isEmpty {
                    handingOver = true
                    let source = CGEventSource(stateID: .hidSystemState)
                    for down in [true, false] {
                        CGEvent(keyboardEventSource: source, virtualKey: Self.escape, keyDown: down)?.post(tap: .cgSessionEventTap)
                    }
                    model.send(urls: urls, to: [device], origin: .drag)
                    PointerLog.write("a drag of \(urls.count) file(s) goes along to \(model.device(device)?.name ?? device)")
                    Task { @MainActor [weak self] in
                        try? await Task.sleep(for: .milliseconds(60))
                        self?.endControlled(tell: device, along: fraction)
                    }
                } else {
                    endControlled(tell: device, along: fraction)
                }
            }
        }
        return true
    }

    /// The computer that used this Mac is done, or gone: what it held down is let go. `tell` is who to say it to, when it can still hear.
    private func endControlled(tell device: String?, along: Float = 0) {
        controlledBy = nil
        controllerWatch?.cancel()
        controllerWatch = nil
        controllerLeftDown = false
        handingOver = false
        model.injector.releaseAll()
        if let device {
            Task { try? await model.tandem?.sendPointerShare(target: device, msg: .leave(along: along)) }
        }
    }

    /// Tells a computer how big the screens of this Mac are, so it can draw them next to its own and find its way back.
    func announce(to device: String) {
        let size = mainSize
        guard size.width > 0, let engine = model.tandem else { return }
        Task { try? await engine.sendPointerShare(target: device, msg: .size(width: UInt32(size.width), height: UInt32(size.height))) }
    }

    // MARK: Whether this Mac can take a pointer

    @ObservationIgnored private var toldReady: [String: (ready: Bool, at: Date)] = [:]

    /// A pointer that came over now would be taken: the computer is allowed to use this Mac, this Mac may play input, and its own pointer is here.
    private func canTake(from device: String) -> Bool {
        isAllowed(device) && AXIsProcessTrusted() && remote == nil
    }

    /// Tells the computers that share their pointer whether this Mac can take theirs, so their edge towards this Mac stays a wall until it can
    /// (see `pointer_ready.rs` on their side). `Size` says yes and `Release` says no; said when it changes, and now and then again.
    private func startReadiness() {
        Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(1500))
                self?.tellReadiness()
            }
        }
    }

    private func tellReadiness() {
        guard let engine = model.tandem else { return }
        let peers = model.devices.filter {
            $0.online && $0.caps.contains("pointer.ping") && [.windows, .linux, .macOs].contains($0.platform) && $0.caps.contains("pointer.ready")
        }
        toldReady = toldReady.filter { id, _ in peers.contains { $0.id == id } }
        let size = mainSize
        for device in peers where controlledBy != device.id && remote?.device != device.id {
            let ready = canTake(from: device.id)
            if let known = toldReady[device.id], known.ready == ready, Date().timeIntervalSince(known.at) < 10 { continue }
            toldReady[device.id] = (ready, Date())
            let id = device.id
            Task {
                try? await engine.sendPointerShare(target: id, msg: ready && size.width > 0 ? .size(width: UInt32(size.width), height: UInt32(size.height)) : .release)
            }
        }
    }

    /// The screens of this Mac changed: everybody is told.
    func announceToAll() {
        for device in model.devices where device.online { announce(to: device.id) }
    }

    func deviceGone(_ id: String) {
        if remote?.device == id { comeBack(along: nil) }
        if controlledBy == id { endControlled(tell: nil) }
    }
}

extension PointerShare {
    /// Whether the pointer of this Mac goes over to `id`: the shared mouse is on and the device has a place next to this screen. The
    /// button in the menu bar panel and the switch on the device's page are this one state.
    func mouseOn(for id: String) -> Bool { enabled && layout[id] != nil }

    /// On, it goes on the side the device was last found on (the right until a check knows better, which starts at once).
    func setMouse(_ on: Bool, for id: String) {
        guard on else {
            layout[id] = nil
            return
        }
        if layout[id] == nil { layout[id] = Placement(edge: DeviceSides.side(of: id) ?? "right", offset: nil) }
        enabled = true
        SideWatch.shared.moved(id)
    }
}
