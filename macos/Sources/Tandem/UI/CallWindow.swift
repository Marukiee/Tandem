import AppKit
import Observation
import SwiftUI
import TandemCore

/// One call on one phone, as its card shows it.
struct CallCard: Identifiable, Equatable {
    enum Phase: Equatable {
        case ringing
        case dialing
        /// Since when, by the clock of this Mac: the phone's own clock can be off by minutes.
        case active(since: Date)
        case missed
    }

    let device: String
    let call: String
    var deviceName: String
    var name: String?
    var number: String?
    var incoming: Bool
    var phase: Phase
    /// Whether the microphone of the phone is off, as the phone last said. During Universal Call: whether this Mac's is.
    var muted = false
    /// Universal Call runs for this call: the phone said it reads the call, and its sound and this Mac's microphone are here.
    var universal = false
    /// When the call went from ringing or Calling to answered while this card was up: it says so for a moment.
    var answeredAt: Date?
    /// Universal Call loses or delays much of the voice from the phone right now (see `UniversalCallAudio.watchConnection`).
    var weakConnection = false

    /// Two phones can give the same id to a call (it is a time in milliseconds), so the phone is part of it.
    var id: String { "\(device)/\(call)" }

    var title: String { name ?? number ?? String(localized: "Unknown number") }
}

/// What one panel shows: its card, and whether the card is in, apart from whether the panel exists, so it can come and go with a spring.
@MainActor
@Observable
final class CallSlot {
    var card: CallCard
    var shown = false

    init(card: CallCard) { self.card = card }
}

/// The small floating window of a call on a phone, like the call popup of WhatsApp: who it is, which phone, and Answer and Decline while
/// it rings, Hang up while it goes on. The talking stays on the phone or its headset, unless it moves here with Universal Call. One card per call, each a panel of its own in the
/// column of floating cards at the top right (`FloatingStack`). A card that is dragged leaves the column and stays where it was put.
///
/// The panels never activate the app or take the keyboard, so a call coming in does not take the cursor out of what is being typed.
@MainActor
final class CallWindow {
    static let shared = CallWindow()

    /// Room for three buttons with their words next to a whole phone number and the name of the phone.
    static let cardWidth: CGFloat = 420
    /// Tight, like the call banner of FaceTime: 14 above and under the avatar and the three lines.
    static let cardHeight: CGFloat = 94
    /// Nested in the height of the card, which is much lower than the other floating cards.
    static let cardRadius: CGFloat = 22
    /// Room around the card for its shadow, the same as the other floating cards (`FloatingCard`): a shadow that reaches past the edge of
    /// a window is cut off in a straight line.
    static let insets = EdgeInsets(top: 12, leading: 28, bottom: 36, trailing: 28)

    /// Set by the model: sends Answer, Decline or Hang up to the phone.
    var onAction: ((_ device: String, _ callId: String, _ action: TandemCallAction) -> Void)?

    /// The calls as the phones last told them, oldest first.
    private var cards: [CallCard] = []
    private var shown: [String: (panel: CallPanel, slot: CallSlot)] = [:]
    /// What takes a card away by itself: a ringing that never ended (the phone went away) or a missed call that was shown.
    private var expiry: [String: Task<Void, Never>] = [:]
    /// Calls whose phone says every minute that they still go on (a phone of 0.3.61 or later). Such a card goes when that stops: an end
    /// that never came through left a card counting on for half an hour.
    private var keptAlive: Set<String> = []
    /// Calls answered with "Answer here": once the phone says they are answered, Universal Call starts for them.
    private var takeOnAnswer: Set<String> = []
    /// Universal Call pressed here and not confirmed by the phone yet: the button turns at once and back when no answer comes.
    private var universalPending: [String: Task<Void, Never>] = [:]
    /// Calls declined or hung up here. The phone reports a declined call as missed, and that is no news to whoever declined it.
    private var closedHere: [String: Date] = [:]
    /// The number this Mac asked a phone to call. Android does not say whom it is calling, so the card takes it from here.
    private var dialed: (device: String, number: String, name: String?, at: Date)?
    private var debugKeep = false

    // MARK: What the phone says

    func received(_ call: TandemCall, from device: String, deviceName: String) {
        defer { sync() }
        let key = "\(device)/\(call.id)"
        let index = cards.firstIndex { $0.id == key }
        switch call.state {
        case .ringing, .dialing:
            guard closedHere[key] == nil else { return }
            let phase: CallCard.Phase = call.state == .ringing && call.incoming ? .ringing : .dialing
            if let index {
                // Ringing is sent again once the phone has looked up the name: the same card, with the name.
                fill(index, from: call, deviceName: deviceName)
                if !cards[index].isActive { cards[index].phase = phase }
            } else {
                cards.append(card(for: call, device: device, deviceName: deviceName, phase: phase))
            }
            // A phone that stops ringing says so. One that is gone says nothing, and its card should not stay forever.
            expire(key, after: .seconds(120))

        case .active:
            guard closedHere[key] == nil else { return }
            expiry.removeValue(forKey: key)?.cancel()
            if let index {
                // Active again while it was active already: the phone says every minute that the call goes on, so a silence of a few
                // minutes means it ended without the end reaching this Mac.
                if cards[index].isActive { keptAlive.insert(key) }
                if keptAlive.contains(key) { expire(key, after: .seconds(180)) }
                fill(index, from: call, deviceName: deviceName)
                if !cards[index].isActive {
                    cards[index].phase = .active(since: Date())
                    cards[index].answeredAt = Date()
                }
                if takeOnAnswer.remove(key) != nil { act(cards[index], .universalCallStart) }
            } else {
                cards.append(card(for: call, device: device, deviceName: deviceName, phase: .active(since: Date())))
            }

        case .ended:
            hungUp(device)
            // The same call cannot go on after its end: a message that was still under way does not bring the card back.
            rememberClosed(key)

        case .missed:
            let known = index.map { cards[$0] }
            hungUp(device, except: key)
            if closedHere.removeValue(forKey: key) != nil {
                remove(key)
                return
            }
            let missed = known ?? card(for: call, device: device, deviceName: deviceName, phase: .missed)
            // The card goes after a few seconds; the notification stays, so the call can be found later.
            Notifier.shared.post(id: "missed.\(call.id)", title: String(localized: "Missed call"), body: missed.title, thread: "calls")
            if let place = cards.firstIndex(where: { $0.id == key }) {
                cards[place].phase = .missed
            } else {
                var shownMissed = missed
                shownMissed.phase = .missed
                cards.append(shownMissed)
            }
            expire(key, after: debugKeep ? .seconds(600) : .seconds(4))
        }
    }

    /// Universal Call started or stopped for the calls of [device], as the phone said.
    func universalCall(device: String, on: Bool) {
        for (key, task) in universalPending where key.hasPrefix("\(device)/") {
            task.cancel()
            universalPending[key] = nil
        }
        var changed = false
        for index in cards.indices where cards[index].device == device && cards[index].isLive && cards[index].universal != on {
            cards[index].universal = on
            changed = true
        }
        if changed { sync() }
    }

    /// The voice of Universal Call from [device] comes through badly, or well again.
    func weakConnection(device: String, weak: Bool) {
        var changed = false
        for index in cards.indices where cards[index].device == device && cards[index].weakConnection != weak {
            cards[index].weakConnection = weak
            changed = true
        }
        if changed { sync() }
    }

    /// Whether a call [device] makes is still waiting for the other side to answer.
    func isDialing(device: String) -> Bool {
        cards.contains { $0.device == device && $0.phase == .dialing }
    }

    /// The phone went out of reach during a call: it cannot say that the call ended, so a card that counts on would be wrong. It goes
    /// after a while, unless the phone is back before that and says the call still goes on.
    func phoneReachable(_ device: String, _ reachable: Bool) {
        for card in cards where card.device == device && card.isActive {
            // Back in reach, the phone says how the call is (`CallMonitor.resend`), which keeps the card or ends it. One that says
            // nothing has no call: its card goes, also when the phone never seemed away and only the end got lost.
            expire(card.id, after: reachable ? .seconds(15) : .seconds(30), inReach: reachable)
        }
    }

    /// The phone was set inactive, or this Mac was: it no longer says how its calls go, and its buttons would be refused.
    func drop(device: String) {
        let gone = cards.filter { $0.device == device }.map(\.id)
        guard !gone.isEmpty else { return }
        gone.forEach(remove)
        sync()
    }

    /// A call this Mac asked a phone to place.
    func dialed(device: String, number: String, name: String?) {
        dialed = (device, number, name, Date())
    }

    private func card(for call: TandemCall, device: String, deviceName: String, phase: CallCard.Phase) -> CallCard {
        var card = CallCard(
            device: device, call: call.id, deviceName: deviceName,
            name: call.name, number: call.number, incoming: call.incoming, phase: phase, muted: call.muted
        )
        if !call.incoming, call.number == nil, let dialed, dialed.device == device, Date().timeIntervalSince(dialed.at) < 60 {
            card.number = dialed.number
            card.name = card.name ?? dialed.name
        }
        return card
    }

    private func fill(_ index: Int, from call: TandemCall, deviceName: String) {
        cards[index].deviceName = deviceName
        if let name = call.name { cards[index].name = name }
        if let number = call.number { cards[index].number = number }
        cards[index].muted = call.muted
    }

    // MARK: Buttons

    func act(_ card: CallCard, _ action: TandemCallAction) {
        onAction?(card.device, card.call, action)
        switch action {
        case .reject, .hangup, .rejectWithMessage:
            // The card goes at once, whether or not the phone could be reached: a card that cannot be closed would be worse.
            rememberClosed(card.id)
            remove(card.id)
            sync()
        case .answer, .silence, .muteMic:
            // The card changes when the phone says what happened, so it never shows a mute that did not take.
            break
        case .universalCallStart, .universalCallStop:
            // Waiting for the phone took over a second and felt like a button that did not take. It turns at once now; a phone that
            // cannot says why and turns it back, and one that says nothing at all (too old for it) is given eight seconds.
            let on = action == .universalCallStart
            universalPending.removeValue(forKey: card.id)?.cancel()
            setUniversal(card.id, on)
            if on {
                let key = card.id
                universalPending[key] = Task { @MainActor [weak self] in
                    try? await Task.sleep(for: .seconds(8))
                    guard !Task.isCancelled, let self else { return }
                    self.universalPending[key] = nil
                    self.setUniversal(key, false)
                }
            }
        }
    }

    /// Answer on the phone and, as soon as it is answered, take the call to this Mac: the phone only moves a call that is answered.
    func answerHere(_ card: CallCard) {
        takeOnAnswer.insert(card.id)
        act(card, .answer)
    }

    private func setUniversal(_ key: String, _ on: Bool) {
        guard let index = cards.firstIndex(where: { $0.id == key }), cards[index].universal != on else { return }
        cards[index].universal = on
        sync()
    }

    // MARK: Coming and going

    private func remove(_ key: String) {
        takeOnAnswer.remove(key)
        keptAlive.remove(key)
        expiry.removeValue(forKey: key)?.cancel()
        cards.removeAll { $0.id == key }
    }

    /// A phone says ended or missed only once it has no call at all, and only of its last one: with a second call that came in during
    /// the first, the first was never said to have ended and kept its card. So every call of that phone is over. A missed call stays for
    /// its few seconds.
    private func hungUp(_ device: String, except key: String? = nil) {
        cards.filter { $0.device == device && $0.id != key && $0.phase != .missed }.map(\.id).forEach(remove)
    }

    private func rememberClosed(_ key: String) {
        closedHere = closedHere.filter { Date().timeIntervalSince($0.value) < 600 }
        closedHere[key] = Date()
    }

    /// Takes a card away when nothing more is heard. [inReach]: the phone is there and stopped saying that its call goes on, so the call is
    /// over and what was paused for it plays again. Out of reach the call may well go on next to this Mac, and the music waits.
    private func expire(_ key: String, after delay: Duration, inReach: Bool = true) {
        expiry[key]?.cancel()
        expiry[key] = Task { @MainActor [weak self] in
            try? await Task.sleep(for: delay)
            guard !Task.isCancelled, let self else { return }
            let device = self.cards.first { $0.id == key }?.device
            self.remove(key)
            if inReach, let device, !self.cards.contains(where: { $0.device == device && $0.phase != .missed }) {
                CallPause.shared.call(.ended, on: device)
            }
            self.sync()
        }
    }

    /// Makes the panels match the calls: a new call springs in at the top of the column, a changed one changes in place, a gone one fades
    /// while the others slide up into its place.
    private func sync() {
        CallsNow.shared.set(cards)
        for card in cards {
            if let existing = shown[card.id] {
                if existing.slot.card != card { withAnimation(.tandem) { existing.slot.card = card } }
            } else {
                let slot = CallSlot(card: card)
                let panel = makePanel(slot)
                shown[card.id] = (panel, slot)
                // The room the panel keeps around its card, so the column lines up the cards and not their shadows.
                FloatingStack.shared.show(panel, room: FloatingStack.Room(top: Self.insets.top, bottom: Self.insets.bottom, side: Self.insets.trailing))
                // One turn later, so the panel is on screen and laid out before the card springs in.
                DispatchQueue.main.async { withAnimation(.tandemSpringy) { slot.shown = true } }
            }
        }
        for (key, gone) in shown where !cards.contains(where: { $0.id == key }) {
            shown.removeValue(forKey: key)
            FloatingStack.shared.remove(gone.panel)
            withAnimation(.tandem) { gone.slot.shown = false }
            let panel = gone.panel
            Task { @MainActor in
                // Long enough for the fade.
                try? await Task.sleep(for: .milliseconds(450))
                panel.orderOut(nil)
            }
        }
    }

    // MARK: The window

    static var panelSize: CGSize {
        CGSize(width: cardWidth + insets.leading + insets.trailing, height: cardHeight + insets.top + insets.bottom)
    }

    private func makePanel(_ slot: CallSlot) -> CallPanel {
        let size = Self.panelSize
        let panel = CallPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: true
        )
        panel.isFloatingPanel = true
        panel.level = .statusBar
        panel.isOpaque = false
        panel.backgroundColor = .clear
        // The card draws its own shadow, which follows the glass.
        panel.hasShadow = false
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.animationBehavior = .none
        panel.title = "Call"

        let root = CallSlotView(
            slot: slot,
            act: { [weak self] card, action in self?.act(card, action) },
            // Put somewhere by hand: out of the column, so the column does not move it back.
            onDragged: { [weak panel] in if let panel { FloatingStack.shared.remove(panel) } }
        )
        let host = CallHostingView(rootView: root)
        host.sizingOptions = []
        // In a plain view and not as the content view itself, for the reason InsertHUD gives: a hosting view that is the content view
        // follows its content with the window frame, and AppKit does not allow that during the window's layout.
        let container = NSView(frame: NSRect(origin: .zero, size: size))
        container.autoresizesSubviews = true
        host.frame = container.bounds
        host.autoresizingMask = [.width, .height]
        container.addSubview(host)
        panel.contentView = container
        return panel
    }

    // MARK: Debug

    /// `TANDEM_DEBUG_CALL=ringing|dialing|active|muted|missed|stack|cycle`: a made up call on a made up phone, for the snapshot harness.
    func debugShow(_ stage: String) {
        debugKeep = true
        func call(_ id: String, _ state: TandemCallState, incoming: Bool = true, name: String? = "Sanne de Vries", number: String? = "+31 6 12345678", muted: Bool = false) -> TandemCall {
            TandemCall(id: id, state: state, incoming: incoming, number: number, name: name, ts: 0, muted: muted)
        }
        let phone = "debug-phone"
        let other = "debug-phone-2"
        switch stage {
        case "dialing":
            received(call("1", .dialing, incoming: false), from: phone, deviceName: "Maruks Telefoon")
        case "active":
            received(call("1", .active), from: phone, deviceName: "Maruks Telefoon")
        case "muted":
            received(call("1", .active, muted: true), from: phone, deviceName: "Maruks Telefoon")
        case "missed":
            received(call("1", .ringing), from: phone, deviceName: "Maruks Telefoon")
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { self.received(call("1", .missed), from: phone, deviceName: "Maruks Telefoon") }
        case "stack":
            received(call("1", .active), from: phone, deviceName: "Maruks Telefoon")
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) {
                self.received(call("1", .ringing, name: nil, number: "+31 20 7654321"), from: other, deviceName: "Werktelefoon")
            }
        case "cycle":
            // The whole life of a call: rings, the name arrives, answered, ended.
            received(call("1", .ringing, name: nil), from: phone, deviceName: "Maruks Telefoon")
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { self.received(call("1", .ringing), from: phone, deviceName: "Maruks Telefoon") }
            DispatchQueue.main.asyncAfter(deadline: .now() + 3.0) { self.received(call("1", .active), from: phone, deviceName: "Maruks Telefoon") }
            DispatchQueue.main.asyncAfter(deadline: .now() + 9.0) { self.received(call("1", .ended), from: phone, deviceName: "Maruks Telefoon") }
        default:
            received(call("1", .ringing), from: phone, deviceName: "Maruks Telefoon")
        }
    }

    /// Where the panels are and what is under a point of each card, for the debug report: the drag area on the words, the buttons on the
    /// buttons.
    func debugHitReport() -> String {
        var lines: [String] = []
        for card in cards {
            guard let panel = shown[card.id]?.panel, let host = panel.contentView?.subviews.first else { continue }
            lines.append("\(card.id) phase \(card.phase.kind) frame \(panel.frame) visible \(panel.isVisible)")
            let points: [(String, CGPoint)] = [
                ("name", CGPoint(x: Self.insets.leading + 100, y: Self.insets.top + 24)),
                ("avatar", CGPoint(x: Self.insets.leading + 38, y: Self.insets.top + Self.cardHeight / 2)),
                ("top edge", CGPoint(x: Self.insets.leading + 180, y: Self.insets.top + 6)),
                ("between", CGPoint(x: Self.insets.leading + 190, y: Self.insets.top + Self.cardHeight / 2)),
                ("right button", CGPoint(x: Self.insets.leading + Self.cardWidth - 16 - 22, y: Self.insets.top + Self.cardHeight / 2)),
                ("margin", CGPoint(x: 4, y: 4)),
            ]
            for (label, point) in points {
                // From the top left, as SwiftUI lays out, to the bottom left of AppKit.
                let inHost = NSPoint(x: point.x, y: host.isFlipped ? point.y : host.bounds.height - point.y)
                let hit = host.hitTest(host.convert(inHost, to: host.superview))
                lines.append("  \(label): \(hit.map { String(describing: type(of: $0)) } ?? "nothing")")
            }
        }
        return (lines.isEmpty ? ["no calls"] : lines).joined(separator: "\n") + "\n"
    }
}

private extension CallCard {
    var isActive: Bool { if case .active = phase { true } else { false } }
    /// Answered, or a call this phone makes that is still ringing on the other side: there is a call to take here.
    var isLive: Bool { isActive || phase == .dialing }
}

/// A panel that can be clicked without waking the app, and that never takes the keys.
private final class CallPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

private final class CallHostingView: NSHostingView<CallSlotView> {
    // A click on Answer should answer, also while another app is in front, and not first bring this window forward.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

// MARK: The card

struct CallSlotView: View {
    let slot: CallSlot
    let act: (CallCard, TandemCallAction) -> Void
    let onDragged: () -> Void

    var body: some View {
        ZStack(alignment: .top) {
            if slot.shown {
                CallCardView(card: slot.card, onDragged: onDragged) { act(slot.card, $0) }
                    .transition(.asymmetric(
                        insertion: .scale(scale: 0.85, anchor: .topTrailing).combined(with: .opacity),
                        removal: .opacity
                    ))
            }
        }
        .padding(CallWindow.insets)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }
}

private struct CallCardView: View {
    let card: CallCard
    let onDragged: () -> Void
    let act: (TandemCallAction) -> Void
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        HStack(spacing: 10) {
            // The picture and the words let the mouse through to the drag area under them; otherwise they would swallow the drag.
            CallAvatar(name: card.name, size: 44)
                .allowsHitTesting(false)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: card.title)
                    .font(.headline)
                    .lineLimit(1)
                    // A whole phone number fits, a long name gets a little smaller before it is cut off.
                    .minimumScaleFactor(0.8)
                status
                Text("via \(card.deviceName)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .allowsHitTesting(false)
            Spacer(minLength: 8)
            buttons
        }
        .padding(.horizontal, 16)
        .frame(width: CallWindow.cardWidth, height: CallWindow.cardHeight)
        // Under the words and the picture, so the card can be dragged by anything that is not a button.
        .background(WindowDragArea(onDragged: onDragged))
        // Plain glass takes on the desktop behind it, and a light desktop under a dark card (or the other way round) washes the words
        // out. A fill in the colour of the appearance under the words keeps them readable on any wallpaper.
        .background(
            RoundedRectangle(cornerRadius: CallWindow.cardRadius, style: .continuous)
                .fill(Color(nsColor: .windowBackgroundColor).opacity(colorScheme == .dark ? 0.7 : 0.62))
        )
        .floatingGlass(in: RoundedRectangle(cornerRadius: CallWindow.cardRadius, style: .continuous))
        .shadow(color: .black.opacity(0.18), radius: 18, y: 8)
    }

    @ViewBuilder private var status: some View {
        Group {
            switch card.phase {
            case .ringing: Text("Incoming call").foregroundStyle(colorScheme == .dark ? Palette.indigoLight : Palette.indigo)
            case .dialing:
                // A phone that pulses while the other side has not answered: a timer alone did not show when that happened.
                Label {
                    Text("Calling…")
                } icon: {
                    Image(systemName: "phone.arrow.up.right.fill").symbolEffect(.pulse)
                }
                .foregroundStyle(.primary)
            case let .active(since):
                // A few seconds of a green "Answered" right when it happens, then the timer.
                TimelineView(.periodic(from: .now, by: 0.5)) { context in
                    if let answeredAt = card.answeredAt, context.date.timeIntervalSince(answeredAt) < 2.5 {
                        Label {
                            Text("Answered")
                        } icon: {
                            Image(systemName: "phone.fill").symbolEffect(.bounce, options: .nonRepeating, value: answeredAt)
                        }
                        .foregroundStyle(Color(nsColor: .systemGreen))
                    } else if card.weakConnection {
                        HStack(spacing: 6) {
                            Text(since, style: .timer).monospacedDigit().foregroundStyle(.primary)
                            Label("Weak connection", systemImage: "wifi.exclamationmark")
                                .labelStyle(.titleAndIcon)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color(nsColor: .systemOrange))
                        }
                    } else {
                        Text(since, style: .timer).monospacedDigit().foregroundStyle(.primary)
                    }
                }
            case .missed: Text("Missed call").foregroundStyle(Color(nsColor: .systemRed))
            }
        }
        .font(.subheadline.weight(.medium))
        .lineLimit(1)
        .id(card.phase.kind)
        .transition(.opacity)
    }

    @ViewBuilder private var buttons: some View {
        HStack(spacing: 2) {
            // Universal Call moves the sound here: the phone reads the call with Shizuku and this Mac's microphone goes back through the
            // phone. The red one stays on the left in every phase, so a second click on Answer cannot hang up.
            switch card.phase {
            case .ringing:
                RoundCallButton(label: "Decline", caption: "Decline", symbol: "phone.down.fill", color: Color(nsColor: .systemRed)) { act(.reject) }
                // Answer keeps the call on the phone; Answer here takes it to this Mac right after (Universal Call).
                RoundCallButton(label: "Answer", caption: "Answer", symbol: "phone.fill", color: Color(nsColor: .systemGreen)) { act(.answer) }
                RoundCallButton(label: "Answer on this Mac", caption: "Answer here", symbol: "laptopcomputer", color: Color(nsColor: .systemGreen)) {
                    CallWindow.shared.answerHere(card)
                }
            case .dialing, .active:
                RoundCallButton(label: "Hang up", caption: "Hang up", symbol: "phone.down.fill", color: Color(nsColor: .systemRed)) { act(.hangup) }
                // The words say how it is (an orange "Muted"), the help says what a click does.
                RoundCallButton(
                    label: card.muted ? "Unmute" : "Mute",
                    caption: card.muted ? "Muted" : "Mute",
                    symbol: card.muted ? "mic.slash.fill" : "mic.fill",
                    color: Color(nsColor: card.muted ? .systemOrange : .systemGray)
                ) { act(.muteMic) }
                // Also while a call this phone makes still rings on the other side: the ringing then plays here.
                RoundCallButton(
                    label: card.universal ? "Back to phone" : "Universal Call",
                    caption: card.universal ? "To phone" : "Take here",
                    symbol: card.universal ? "iphone" : "laptopcomputer.and.arrow.down",
                    color: Color(nsColor: card.universal ? .systemBlue : .systemGray)
                ) { act(card.universal ? .universalCallStop : .universalCallStart) }
            case .missed:
                EmptyView()
            }
        }
    }
}

private extension CallCard.Phase {
    var kind: Int {
        switch self {
        case .ringing: 0
        case .dialing: 1
        case .active: 2
        case .missed: 3
        }
    }
}

/// The person as a coloured disc with their initials, or a figure for a number without a name. The colour comes from the name, so the
/// same person always gets the same one (on the other computers too: `callcard.js` does the same sum).
private struct CallAvatar: View {
    let name: String?
    let size: CGFloat

    private static let colors: [UInt32] = [0x5B5BD6, 0x934464, 0x2F8F83, 0xC0642B, 0x3E7CC9, 0x7A4FB5]

    private var initials: String {
        let words = (name ?? "").split(separator: " ").filter { $0.first?.isLetter == true }
        return words.prefix(2).compactMap(\.first).map { String($0).uppercased() }.joined()
    }

    private var color: Color {
        // Not `hashValue`, which changes with every start of the app.
        let sum = (name ?? "").unicodeScalars.reduce(0) { ($0 &* 31 &+ Int($1.value)) & 0xFFFFFF }
        return Color(hex: Self.colors[sum % Self.colors.count])
    }

    var body: some View {
        ZStack {
            Circle().fill(LinearGradient(colors: [color.opacity(0.82), color], startPoint: .top, endPoint: .bottom))
            if initials.isEmpty {
                Image(systemName: "person.fill")
                    .font(.system(size: size * 0.42, weight: .medium))
            } else {
                Text(verbatim: initials)
                    .font(.system(size: size * 0.4, weight: .semibold, design: .rounded))
            }
        }
        .foregroundStyle(.white)
        .frame(width: size, height: size)
    }
}

/// A round button on the card. On glass, so a fill of its own and not more glass.
struct RoundCallButton: View {
    let label: LocalizedStringKey
    /// A word or two under the button: an icon alone did not say enough (Mark, 2026-12-08).
    let caption: LocalizedStringKey
    let symbol: String
    let color: Color
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(systemName: symbol)
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 44, height: 44)
                    .background(Circle().fill(color))
                    // Under the pointer only the colour changes; growing with it was too much (Mark, 2026-12-08).
                    .overlay(Circle().fill(.white.opacity(hovering ? 0.22 : 0)).animation(.easeOut(duration: 0.12), value: hovering))
                Text(caption)
                    .font(.caption2.weight(.medium))
                    .foregroundStyle(hovering ? .primary : .secondary)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
                    .frame(width: 62)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.bouncy)
        .focusEffectDisabled()
        .onHover { hovering = $0 }
        .help(Text(label))
        .accessibilityLabel(Text(label))
        .transition(.scale(scale: 0.6).combined(with: .opacity))
    }
}

/// Moves the window when it is dragged, under everything on the card that is not a button. By hand and not with `performDrag`, so it is
/// known when the card was moved and it can leave the column.
private struct WindowDragArea: NSViewRepresentable {
    let onDragged: () -> Void

    func makeNSView(context: Context) -> DragView { DragView() }
    func updateNSView(_ nsView: DragView, context: Context) { nsView.onDragged = onDragged }

    final class DragView: NSView {
        var onDragged: (() -> Void)?
        private var grab: NSPoint?
        private var moved = false

        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

        override func mouseDown(with event: NSEvent) {
            grab = NSEvent.mouseLocation
            moved = false
        }

        override func mouseDragged(with event: NSEvent) {
            guard let window, let grab else { return }
            let now = NSEvent.mouseLocation
            let step = NSPoint(x: now.x - grab.x, y: now.y - grab.y)
            // A click that wobbles a pixel is not a drag.
            if !moved, abs(step.x) + abs(step.y) < 3 { return }
            if !moved {
                moved = true
                onDragged?()
            }
            window.setFrameOrigin(NSPoint(x: window.frame.minX + step.x, y: window.frame.minY + step.y))
            self.grab = now
        }

        override func mouseUp(with event: NSEvent) {
            grab = nil
        }
    }
}
