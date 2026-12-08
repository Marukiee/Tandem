import SwiftUI
import TandemCore

/// Tabs as one row of words with a single indigo pill that slides to the one chosen, like the pill of the sidebar. The segmented control
/// of the system drew a blue that belongs to no other part of Tandem.
struct PillTabs<Tab: Hashable>: View {
    let tabs: [(tab: Tab, title: LocalizedStringKey)]
    @Binding var selection: Tab
    @Namespace private var pill

    var body: some View {
        HStack(spacing: 2) {
            ForEach(tabs, id: \.tab) { item in
                Button {
                    withAnimation(.tandem) { selection = item.tab }
                } label: {
                    Text(item.title)
                        .font(.callout.weight(.semibold))
                        .foregroundStyle(selection == item.tab ? AnyShapeStyle(.white) : AnyShapeStyle(.secondary))
                        .lineLimit(1)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 5)
                        .background {
                            if selection == item.tab {
                                Capsule().fill(Palette.indigo).matchedGeometryEffect(id: "tab", in: pill)
                            }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selection == item.tab ? .isSelected : [])
            }
        }
        .padding(3)
        .background(Capsule().fill(Color.primary.opacity(0.07)))
    }
}

/// How a call reads in the lists: an arrow in or out, red when missed.
enum CallText {
    static func symbol(_ kind: TandemCallKind) -> String {
        switch kind {
        case .incoming: "phone.arrow.down.left.fill"
        case .outgoing: "phone.arrow.up.right.fill"
        case .missed: "phone.down.fill"
        case .rejected: "phone.down.circle.fill"
        case .other: "phone.fill"
        }
    }

    static func label(_ kind: TandemCallKind) -> String {
        switch kind {
        case .incoming: String(localized: "Incoming")
        case .outgoing: String(localized: "Outgoing")
        case .missed: String(localized: "Missed")
        case .rejected: String(localized: "Declined")
        case .other: String(localized: "Call")
        }
    }

    static func color(_ kind: TandemCallKind) -> Color {
        kind == .missed ? Color(nsColor: .systemRed) : .secondary
    }

    /// 0:42, 12:05 or 1:02:30.
    static func duration(_ seconds: UInt32) -> String {
        let s = Int(seconds)
        return s >= 3600 ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60) : String(format: "%d:%02d", s / 60, s % 60)
    }

    static func id(_ call: TandemPhoneCall) -> String { "\(call.date)/\(call.number)" }

    /// The name the phone gave, or the one in its contacts, or the number.
    @MainActor static func name(_ call: TandemPhoneCall, contacts: PhoneContacts) -> String {
        if !call.name.isEmpty { return call.name }
        if let known = contacts.contact(for: call.number), !known.name.isEmpty { return known.name }
        return call.number.isEmpty ? String(localized: "Unknown number") : call.number
    }
}

/// The left column of the Calls tab: the call that goes on right now at the top, then the history of the phone.
struct CallsList: View {
    let device: TandemDevice
    let search: String
    @Binding var selection: String?

    private var calls: PhoneCalls { PhoneCalls.of(device.id) }
    private var contacts: PhoneContacts { PhoneContacts.of(device.id) }

    private var shown: [TandemPhoneCall] {
        let query = search.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return calls.calls }
        return calls.calls.filter { call in
            CallText.name(call, contacts: contacts).localizedCaseInsensitiveContains(query) || call.number.contains(query)
        }
    }

    var body: some View {
        let live = CallsNow.shared.cards.filter { $0.device == device.id && $0.phase != .missed }
        let shown = shown
        ScrollView {
            LazyVStack(spacing: 2) {
                ForEach(live) { card in
                    LiveCallRow(card: card)
                        .padding(.bottom, 6)
                }
                switch calls.load {
                case .idle, .loading where calls.calls.isEmpty:
                    PillSpinner(size: 18).padding(.top, 30)
                case let .refused(why) where calls.calls.isEmpty:
                    CallsNotice(text: Self.text(for: why))
                case .unsupported:
                    CallsNotice(text: String(localized: "Update Tandem on the phone to see its calls here."))
                case let .failed(reason) where calls.calls.isEmpty:
                    CallsNotice(text: reason)
                default:
                    EmptyView()
                }
                ForEach(shown, id: \.date) { call in
                    Button {
                        selection = CallText.id(call)
                    } label: {
                        CallRow(call: call, name: CallText.name(call, contacts: contacts), selected: selection == CallText.id(call))
                    }
                    .buttonStyle(.plain)
                }
                if shown.isEmpty && !search.isEmpty {
                    Text("No calls found").font(.callout).foregroundStyle(.secondary).padding(.top, 30)
                } else if shown.isEmpty, calls.load == .ready {
                    Text("No calls yet").font(.callout).foregroundStyle(.secondary).padding(.top, 30)
                }
                if calls.more && search.isEmpty {
                    PillSpinner(size: 18)
                        .padding(10)
                        .onAppear { Task { await calls.loadMore() } }
                }
            }
            .padding(.horizontal, 8)
            .padding(.top, 2)
            .padding(.bottom, 10)
            .animation(.tandem, value: shown.map(\.date))
            .animation(.tandem, value: live.map(\.id))
            // As in the sidebar: the fill of the chosen row is there at once and fades in quickly; gliding from row to row was too much.
            .animation(.easeOut(duration: 0.12), value: selection)
        }
        .scrollContentBackground(.hidden)
        .task(id: "\(device.id)-\(device.online)") {
            await calls.refresh(caps: device.caps, online: device.online)
            await contacts.loadAll(caps: device.caps)
        }
        .onChange(of: live.count) { old, new in
            // A call that just ended is written into the phone's history a moment later.
            guard new < old else { return }
            Task {
                try? await Task.sleep(for: .seconds(2))
                await calls.refresh(caps: device.caps, online: device.online)
            }
        }
    }

    private static func text(for why: PhoneMessages.Refusal) -> String {
        switch why {
        case .off: String(localized: "Messages is off for this Mac on the phone")
        case .noPermission: String(localized: "Allow Tandem to read the call history on the phone: Settings, Apps, Tandem, Permissions, Call logs.")
        case .offline: String(localized: "The phone is not connected")
        case .unavailable: String(localized: "This phone has no calls to show")
        }
    }
}

private struct CallsNotice: View {
    let text: String

    var body: some View {
        Text(verbatim: text)
            .font(.callout)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 20)
            .padding(.top, 30)
    }
}

/// The call that goes on now, at the top of the list: green, so it stands apart from the history under it.
private struct LiveCallRow: View {
    let card: CallCard

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        HStack(spacing: 10) {
            Avatar(name: card.name ?? "", address: card.number ?? "", size: 40)
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: card.title).font(.body.weight(.semibold)).lineLimit(1)
                LiveCallStatus(card: card).font(.callout)
            }
            Spacer(minLength: 4)
            Image(systemName: card.universal ? "laptopcomputer" : "iphone")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Color(nsColor: .systemGreen))
                .help(card.universal ? Text("The call plays on this Mac") : Text("The call plays on the phone"))
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 10)
        .background(shape.fill(Color(nsColor: .systemGreen).opacity(0.14)))
    }
}

/// Where a call stands, the way the call card says it.
struct LiveCallStatus: View {
    let card: CallCard

    var body: some View {
        switch card.phase {
        case .ringing: Text("Incoming call").foregroundStyle(Color(nsColor: .systemGreen))
        case .dialing: Text("Calling…").foregroundStyle(.secondary)
        case let .active(since):
            HStack(spacing: 6) {
                Text(since, style: .timer).monospacedDigit().foregroundStyle(.secondary)
                if card.weakConnection {
                    Label("Weak connection", systemImage: "wifi.exclamationmark").foregroundStyle(Color(nsColor: .systemOrange))
                }
            }
        case .missed: Text("Missed call").foregroundStyle(Color(nsColor: .systemRed))
        }
    }
}

private struct CallRow: View {
    let call: TandemPhoneCall
    let name: String
    let selected: Bool
    @State private var hovering = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
        HStack(spacing: 10) {
            Avatar(name: call.name, address: call.number, size: 40)
            VStack(alignment: .leading, spacing: 1) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(verbatim: name)
                        .font(.body.weight(.semibold))
                        .foregroundStyle(call.kind == .missed ? AnyShapeStyle(Color(nsColor: .systemRed)) : AnyShapeStyle(.primary))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    Text(verbatim: MessagesText.listTime(call.date)).font(.callout).foregroundStyle(.secondary)
                }
                HStack(spacing: 5) {
                    Image(systemName: CallText.symbol(call.kind)).font(.system(size: 11, weight: .semibold))
                    Text(verbatim: CallText.label(call.kind))
                    if call.duration > 0 {
                        Text(verbatim: "·")
                        Text(verbatim: CallText.duration(call.duration)).monospacedDigit()
                    }
                }
                .font(.callout)
                .foregroundStyle(CallText.color(call.kind))
            }
        }
        .padding(.vertical, 8)
        .padding(.horizontal, 10)
        .background {
            ZStack {
                shape.fill(Color.primary.opacity(hovering && !selected ? hoverOpacity : 0))
                if selected {
                    shape.fill(Palette.indigo.opacity(0.16)).transition(.opacity)
                }
            }
        }
        .contentShape(shape)
        .onHover { hovering = $0 }
        .animation(.tandemFade, value: hovering)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The right side of the Calls tab: the call that goes on, big and with its buttons; otherwise the call chosen in the list.
struct CallsDetail: View {
    let device: TandemDevice
    let selection: String?
    let onMessage: (_ number: String, _ name: String) -> Void

    private var calls: PhoneCalls { PhoneCalls.of(device.id) }
    private var contacts: PhoneContacts { PhoneContacts.of(device.id) }

    var body: some View {
        let live = CallsNow.shared.cards.first { $0.device == device.id && $0.phase != .missed }
        Group {
            if let live {
                LiveCallPanel(card: live)
            } else if let selection, let call = calls.calls.first(where: { CallText.id($0) == selection }) {
                CallDetail(device: device, call: call, name: CallText.name(call, contacts: contacts), history: calls.calls(with: call.number), onMessage: onMessage)
            } else {
                VStack(spacing: 10) {
                    Image(systemName: "phone.fill").font(.system(size: 34, weight: .medium)).foregroundStyle(Palette.indigo)
                    Text(calls.calls.isEmpty ? "No calls yet" : "Choose a call").font(.title3.weight(.semibold))
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .animation(.tandem, value: live?.id)
    }
}

/// The call that goes on, with the same buttons as its card.
private struct LiveCallPanel: View {
    let card: CallCard

    var body: some View {
        VStack(spacing: 14) {
            Avatar(name: card.name ?? "", address: card.number ?? "", size: 96)
            VStack(spacing: 4) {
                Text(verbatim: card.title).font(.title2.weight(.semibold)).lineLimit(1)
                LiveCallStatus(card: card).font(.title3.weight(.medium))
                Label {
                    Text(card.universal ? "The call plays on this Mac" : "The call plays on the phone")
                } icon: {
                    Image(systemName: card.universal ? "laptopcomputer" : "iphone")
                }
                .font(.callout)
                .foregroundStyle(.secondary)
                .padding(.top, 2)
            }
            HStack(spacing: 14) {
                switch card.phase {
                case .ringing:
                    RoundCallButton(label: "Decline", caption: "Decline", symbol: "phone.down.fill", color: Color(nsColor: .systemRed)) {
                        CallWindow.shared.act(card, .reject)
                    }
                    RoundCallButton(label: "Answer", caption: "Answer", symbol: "phone.fill", color: Color(nsColor: .systemGreen)) {
                        CallWindow.shared.act(card, .answer)
                    }
                    RoundCallButton(label: "Answer on this Mac", caption: "Answer here", symbol: "laptopcomputer", color: Color(nsColor: .systemGreen)) {
                        CallWindow.shared.answerHere(card)
                    }
                case .dialing, .active:
                    RoundCallButton(label: "Hang up", caption: "Hang up", symbol: "phone.down.fill", color: Color(nsColor: .systemRed)) {
                        CallWindow.shared.act(card, .hangup)
                    }
                    RoundCallButton(
                        label: card.muted ? "Unmute" : "Mute",
                        caption: card.muted ? "Muted" : "Mute",
                        symbol: card.muted ? "mic.slash.fill" : "mic.fill",
                        color: Color(nsColor: card.muted ? .systemOrange : .systemGray)
                    ) { CallWindow.shared.act(card, .muteMic) }
                    RoundCallButton(
                        label: card.universal ? "Back to phone" : "Universal Call",
                        caption: card.universal ? "To phone" : "Take here",
                        symbol: card.universal ? "iphone" : "laptopcomputer.and.arrow.down",
                        color: Color(nsColor: card.universal ? .systemBlue : .systemGray)
                    ) { CallWindow.shared.act(card, card.universal ? .universalCallStop : .universalCallStart) }
                case .missed:
                    EmptyView()
                }
            }
            .padding(.top, 6)
        }
        .padding(30)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// One call from the history: who, call back or write, and the other calls with the same number.
private struct CallDetail: View {
    let device: TandemDevice
    let call: TandemPhoneCall
    let name: String
    let history: [TandemPhoneCall]
    let onMessage: (_ number: String, _ name: String) -> Void

    var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                Avatar(name: call.name, address: call.number, size: 80)
                    .padding(.top, 40)
                VStack(spacing: 3) {
                    Text(verbatim: name).font(.title2.weight(.semibold)).lineLimit(1)
                    if name != call.number, !call.number.isEmpty {
                        Text(verbatim: call.number).font(.callout).foregroundStyle(.secondary)
                    }
                }
                if !call.number.isEmpty {
                    HStack(spacing: 14) {
                        RoundCallButton(label: "Call", caption: "Call", symbol: "phone.fill", color: Color(nsColor: .systemGreen)) {
                            CallConfirmation.shared.ask(device: device, number: call.number, name: name == call.number ? nil : name)
                        }
                        RoundCallButton(label: "Message", caption: "Message", symbol: "message.fill", color: Palette.indigo) {
                            onMessage(call.number, name == call.number ? "" : name)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    Text("Recent calls")
                        .font(.callout.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 14)
                        .padding(.bottom, 6)
                    ForEach(history.prefix(30), id: \.date) { item in
                        HStack(spacing: 8) {
                            Image(systemName: CallText.symbol(item.kind))
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(CallText.color(item.kind))
                                .frame(width: 18)
                            Text(verbatim: CallText.label(item.kind)).foregroundStyle(CallText.color(item.kind))
                            Spacer(minLength: 8)
                            if item.duration > 0 {
                                Text(verbatim: CallText.duration(item.duration)).monospacedDigit().foregroundStyle(.secondary)
                            }
                            Text(verbatim: Self.when(item.date)).foregroundStyle(.secondary)
                        }
                        .font(.callout)
                        .padding(.vertical, 7)
                        .padding(.horizontal, 14)
                    }
                }
                .padding(.vertical, 10)
                .background(RoundedRectangle(cornerRadius: 16, style: .continuous).fill(Color.primary.opacity(0.05)))
                .frame(maxWidth: 420)
                .padding(.top, 8)
            }
            .padding(.horizontal, 24)
            .padding(.bottom, 24)
            .frame(maxWidth: .infinity)
        }
        .scrollContentBackground(.hidden)
    }

    private static func when(_ ms: UInt64) -> String {
        Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
    }
}
