import AppKit
import TandemCore
import TandemLogic

/// Files that another computer dropped on the edge of its screen towards this Mac, carried here by the pointer. Linux under Wayland
/// cannot let a drag run on over the edge, so the button is already up when the files arrive: they hang under the pointer as an icon
/// instead, and the next press puts them down where it is, in a field of a website or any app that takes files. Under the hood the icon
/// is a small panel right under the pointer, so the press (of this Mac's own mouse, or one played here for the computer that uses it)
/// lands on it and starts a real drag of the system with the files; the release drops them. Nothing pressed in time, or Escape: they go
/// where a drop on the edge has always put them (`DragLanding`).
///
/// Right under the pointer only while the press belongs to the same movement: the button is still down, or the files came within two
/// seconds of the pointer coming over. Otherwise, and after a few seconds without a press, they wait on a card beside the pointer, which
/// catches no click or scroll meant for something else (R-D7). A drag of the system takes no files once it runs, so a drag that is still
/// held waits for every file of the offer before it starts (R-D8).
@MainActor
final class DragCarrier {
    static let shared = DragCarrier()

    private var files: [URL] = []
    /// Of the offer the files belong to: how many are in (or failed), how many it has, and when the last one came.
    private var arrived = 0
    private var expected: Int?
    private var lastArrival = Date()
    private var from = ""
    private var name = ""
    private var panel: CarrierPanel?
    private var follow: Timer?
    private var giveUp: Task<Void, Never>?
    private var pickUp: Task<Void, Never>?
    /// The press that started the drag, so its release is let through and nothing else is taken for one.
    private var dragging = false
    /// Escape on this Mac's own keyboard, in another app or in Tandem.
    private var escape: [Any] = []
    /// Waiting beside the pointer instead of under it.
    private var onCard = false
    private var toCard: Task<Void, Never>?
    private var scrollPass: Task<Void, Never>?

    var carrying: Bool { !files.isEmpty }

    /// Files from `device` arrived while it shares its pointer with this Mac. Taken (true) to hang under the pointer; false when this
    /// is not such a moment and the caller lands them as before.
    /// `arrived` of the `expected` files of its offer are in now (or failed).
    func carry(_ url: URL, name: String, from device: String, arrived: Int, expected: Int?) -> Bool {
        guard PointerShare.shared.isPeer(device), !dragging else { return false }
        if carrying, from != device { putAway() }
        let first = !carrying
        from = device
        self.name = name
        files.append(url)
        self.arrived = arrived
        self.expected = expected
        lastArrival = Date()
        if first {
            let held = NSEvent.pressedMouseButtons & 1 != 0
            onCard = !CarryRules.underPointer(buttonDown: held, sinceCrossing: PointerShare.shared.sinceArrival(from: device))
        }
        show()
        // The pointer may still be over there: it has a while to come, then a while for the press.
        restartGiveUp(seconds: 30)
        if !onCard { restartToCard() }
        pickUpIfHeld()
        return true
    }

    /// A file of the offer that failed still counts, so a held drag does not wait for it.
    func failed(from device: String, arrived: Int) {
        guard carrying, device == from else { return }
        self.arrived = arrived
    }

    /// No press came: the files step aside, so the next click lands where it was meant. While the button is still held (files of one
    /// drag still coming in) it keeps looking, and steps aside as soon as the button is let go without a drag.
    private func restartToCard() {
        toCard?.cancel()
        toCard = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(3))
            while let self, !Task.isCancelled, self.carrying, !self.dragging, NSEvent.pressedMouseButtons & 1 != 0 {
                try? await Task.sleep(for: .milliseconds(300))
            }
            guard let self, !Task.isCancelled, self.carrying, !self.dragging else { return }
            self.onCard = true
            self.show()
        }
    }

    /// A drag that came over the edge from that computer with the button of this Mac's mouse still down: the drag goes on here at once,
    /// so the files are let go wherever the button comes up, not with a press later. The press is played onto the panel under the
    /// pointer, which starts a real drag of the system; the button the person holds ends it. Files of one drag come one by one, so it
    /// waits a moment for the rest, which a drag cannot take in once it has started.
    private func pickUpIfHeld() {
        pickUp?.cancel()
        pickUp = Task { @MainActor [weak self] in
            repeat {
                try? await Task.sleep(for: .milliseconds(150))
            } while !Task.isCancelled && self.map {
                !CarryRules.readyToPickUp(arrived: $0.arrived, expected: $0.expected, sinceLast: Date().timeIntervalSince($0.lastArrival))
            } == true
            guard let self, !Task.isCancelled, self.carrying, !self.dragging, NSEvent.pressedMouseButtons & 1 != 0 else { return }
            let share = PointerShare.shared
            guard share.remote == nil, share.controlledBy == nil else { return }
            self.onCard = false
            self.show()
            let at = CGEvent(source: nil)?.location ?? .zero
            CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: .leftMouseDown, mouseCursorPosition: at, mouseButton: .left)?
                .post(tap: .cgSessionEventTap)
        }
    }

    /// A press is about to be played here for the computer that uses the pointer: the panel is put exactly under the pointer first, in
    /// case the last movement came after the last step of the timer.
    func beforePress(from device: String) {
        guard carrying, device == from, !onCard else { return }
        moveToPointer()
    }

    /// Escape from the computer that uses the pointer: the files go to the folder after all.
    func cancel(from device: String) {
        guard carrying, device == from, !dragging else { return }
        putAway()
    }

    // MARK: Showing

    private func show() {
        let panel = self.panel ?? CarrierPanel()
        self.panel = panel
        panel.view.update(files: files, carrier: self, card: onCard)
        panel.orderFrontRegardless()
        if escape.isEmpty {
            let pressed: (NSEvent) -> Void = { event in
                guard event.keyCode == 53 else { return }
                MainActor.assumeIsolated { DragCarrier.shared.cancel(from: DragCarrier.shared.from) }
            }
            if let global = NSEvent.addGlobalMonitorForEvents(matching: .keyDown, handler: pressed) { escape.append(global) }
            if let local = NSEvent.addLocalMonitorForEvents(matching: .keyDown, handler: { pressed($0); return $0 }) { escape.append(local) }
        }
        follow?.invalidate()
        follow = nil
        if onCard {
            // Beside the pointer and still, so it can be picked up from there, or ignored.
            let at = NSEvent.mouseLocation
            let frame = panel.frame
            panel.setFrameOrigin(NSPoint(x: at.x + 18, y: at.y - frame.height - 18))
            panel.alphaValue = 1
            panel.ignoresMouseEvents = false
            panel.view.armed = true
            return
        }
        moveToPointer()
        // Under the pointer, the way a dragged file sits there, while it is on this Mac.
        follow = Timer.scheduledTimer(withTimeInterval: 1.0 / 60, repeats: true) { _ in
            MainActor.assumeIsolated { DragCarrier.shared.moveToPointer() }
        }
    }

    /// A scroll under the pointer is for what is under the panel: it is let through and played again there.
    fileprivate func scrolled(_ event: NSEvent) {
        guard let panel, !onCard, let copy = event.cgEvent?.copy() else { return }
        panel.ignoresMouseEvents = true
        panel.view.armed = false
        copy.post(tap: .cgSessionEventTap)
        scrollPass?.cancel()
        scrollPass = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(400))
            guard let self, !Task.isCancelled else { return }
            self.scrollPass = nil
            self.moveToPointer()
        }
    }

    /// Right under the pointer while it is on this Mac (used from here, or by the computer the files came from), so a press lands on
    /// the panel; out of sight and out of the way while the pointer is on another computer.
    fileprivate func moveToPointer() {
        guard let panel, !dragging, !onCard else { return }
        if let scrollPass, !scrollPass.isCancelled, panel.ignoresMouseEvents {
            // Still letting a scroll through: only follow the pointer.
            let at = NSEvent.mouseLocation
            panel.setFrameOrigin(NSPoint(x: at.x - panel.frame.width / 2, y: at.y - panel.frame.height / 2))
            return
        }
        let share = PointerShare.shared
        let here = share.controlledBy == from || (share.controlledBy == nil && share.remote == nil)
        panel.alphaValue = here ? 1 : 0
        panel.ignoresMouseEvents = !here
        panel.view.armed = here
        let at = NSEvent.mouseLocation
        panel.setFrameOrigin(NSPoint(x: at.x - panel.frame.width / 2, y: at.y - panel.frame.height / 2))
    }

    private func restartGiveUp(seconds: Int) {
        giveUp?.cancel()
        giveUp = Task { @MainActor in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled, !self.dragging else { return }
            self.putAway()
        }
    }

    private func close() {
        escape.forEach(NSEvent.removeMonitor)
        escape = []
        follow?.invalidate()
        follow = nil
        giveUp?.cancel()
        giveUp = nil
        pickUp?.cancel()
        pickUp = nil
        toCard?.cancel()
        toCard = nil
        scrollPass?.cancel()
        scrollPass = nil
        onCard = false
        panel?.orderOut(nil)
        panel = nil
        files = []
        dragging = false
    }

    /// Where a drop on the edge has always put the files, and the folder shown.
    private func putAway() {
        let (carried, device, label) = (files, from, name)
        close()
        for file in carried { DragLanding.shared.land(file, name: carried.count == 1 ? label : file.lastPathComponent, from: device) }
    }

    // MARK: The drag

    fileprivate func pressed(_ event: NSEvent, in view: CarrierView) {
        guard carrying, !dragging else { return }
        dragging = true
        giveUp?.cancel()
        // Marked before the drag starts: wherever the person lets go, the copy that lands there carries it.
        files.forEach(Quarantine.mark)
        let items = files.map { url -> NSDraggingItem in
            let item = NSDraggingItem(pasteboardWriter: url as NSURL)
            let icon = NSWorkspace.shared.icon(forFile: url.path)
            item.setDraggingFrame(NSRect(x: 0, y: 0, width: 48, height: 48), contents: icon)
            return item
        }
        view.beginDraggingSession(with: items, event: event, source: view)
        // Out of the way at once: under the pointer it would be the place of the drop itself.
        panel?.alphaValue = 0
        panel?.ignoresMouseEvents = true
    }

    fileprivate func ended(operation: NSDragOperation) {
        let (carried, device) = (files, from)
        let deviceName = EngineModel.shared.device(device)?.name ?? "?"
        if operation.isEmpty {
            putAway()
            return
        }
        close()
        // A drop that was not a move: the app that took the file may keep reading it where it lies (a media pool) or still be copying it,
        // and the folder it waits in is swept after a day. Later the file goes to the downloads, where it stays.
        if !operation.contains(.move) {
            let paths = carried.map(\.path)
            Task.detached(priority: .utility) {
                try? await Task.sleep(for: .seconds(30))
                for path in paths where FileManager.default.fileExists(atPath: path) { _ = DragLanding.rescue(path) }
            }
        }
        EngineModel.shared.showToast(carried.count == 1
            ? String(localized: "\(carried[0].lastPathComponent) from \(deviceName) was put down")
            : String(localized: "\(carried.count) files from \(deviceName) were put down"))
    }
}

/// The small window that hangs under the pointer with the icon of the files.
private final class CarrierPanel: NSPanel {
    let view = CarrierView(frame: NSRect(x: 0, y: 0, width: 56, height: 56))

    init() {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 56, height: 56), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        level = .popUpMenu
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        contentView = view
    }
}

private final class CarrierView: NSView, NSDraggingSource {
    weak var carrier: DragCarrier?
    var armed = false
    private let image = NSImageView()
    private let badge = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        image.frame = bounds.insetBy(dx: 4, dy: 4)
        image.imageScaling = .scaleProportionallyUpOrDown
        addSubview(image)
        badge.font = .systemFont(ofSize: 11, weight: .bold)
        badge.textColor = .white
        badge.alignment = .center
        badge.wantsLayer = true
        badge.layer?.backgroundColor = NSColor.systemIndigo.cgColor
        badge.layer?.cornerRadius = 9
        badge.frame = NSRect(x: bounds.maxX - 22, y: bounds.maxY - 20, width: 22, height: 18)
        addSubview(badge)
    }

    required init?(coder: NSCoder) { nil }

    func update(files: [URL], carrier: DragCarrier, card: Bool) {
        self.carrier = carrier
        image.image = files.first.map { NSWorkspace.shared.icon(forFile: $0.path) }
        image.alphaValue = card ? 1 : 0.85
        // On the card it is a thing of its own to pick up, so it gets a ground and says what it is.
        wantsLayer = true
        layer?.backgroundColor = card ? NSColor.windowBackgroundColor.withAlphaComponent(0.92).cgColor : nil
        layer?.cornerRadius = 12
        layer?.borderWidth = card ? 1 : 0
        layer?.borderColor = NSColor.separatorColor.cgColor
        toolTip = card ? files.map(\.lastPathComponent).joined(separator: "\n") : nil
        badge.isHidden = files.count < 2
        badge.stringValue = "\(files.count)"
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func scrollWheel(with event: NSEvent) {
        MainActor.assumeIsolated { carrier?.scrolled(event) }
    }

    override func mouseDown(with event: NSEvent) {
        guard armed else { return }
        armed = false
        MainActor.assumeIsolated { carrier?.pressed(event, in: self) }
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .outsideApplication ? [.copy, .move, .generic] : [.copy]
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        MainActor.assumeIsolated { carrier?.ended(operation: operation) }
    }
}
