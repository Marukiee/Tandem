import Foundation
import Observation
import TandemCore

/// The call history of one phone, beside its messages: newest first, page after page as the list scrolls. Only a phone that says
/// `sms.calls` is asked; an older one never answers that question.
@MainActor
@Observable
final class PhoneCalls {
    enum Load: Equatable {
        case idle
        case loading
        case ready
        case refused(PhoneMessages.Refusal)
        case failed(String)
        /// The phone is too old to hand out its calls.
        case unsupported
    }

    let device: String
    private(set) var calls: [TandemPhoneCall] = []
    private(set) var more = false
    private(set) var load: Load = .idle
    @ObservationIgnored private var loadingMore = false

    private static var phones: [String: PhoneCalls] = [:]

    static func of(_ device: String) -> PhoneCalls {
        if let known = phones[device] { return known }
        let made = PhoneCalls(device: device)
        phones[device] = made
        return made
    }

    private init(device: String) {
        self.device = device
    }

    /// The newest calls, again from the top.
    func refresh(caps: [String], online: Bool) async {
        guard caps.contains("sms.calls") else {
            load = .unsupported
            return
        }
        guard online else {
            if calls.isEmpty { load = .refused(.offline) }
            return
        }
        guard let engine = EngineModel.shared.tandem else { return }
        if calls.isEmpty { load = .loading }
        do {
            let page = try await engine.smsCalls(target: device, before: 0, limit: 60)
            calls = page.items
            more = page.more
            load = .ready
        } catch {
            load = Self.load(of: error)
        }
    }

    func loadMore() async {
        guard more, !loadingMore, let last = calls.last, let engine = EngineModel.shared.tandem else { return }
        loadingMore = true
        defer { loadingMore = false }
        guard let page = try? await engine.smsCalls(target: device, before: last.date, limit: 60) else { return }
        // "At or before": what has the same time as the last one is in both pages.
        let known = Set(calls.map { "\($0.date)/\($0.number)" })
        let new = page.items.filter { !known.contains("\($0.date)/\($0.number)") }
        calls += new
        more = page.more && !new.isEmpty
    }

    /// The calls with the same number as [call], newest first, as far as they are loaded.
    func calls(with number: String) -> [TandemPhoneCall] {
        let key = PhoneContacts.key(number)
        return calls.filter { PhoneContacts.key($0.number) == key }
    }

    private static func load(of error: Error) -> Load {
        switch PhoneMessages.state(of: error) {
        case let .refused(why): .refused(why)
        default: .failed(PhoneMessages.text(of: error))
        }
    }
}

/// The calls on the cards right now, for the pages that show them beside the cards (the Calls list of Messages).
@MainActor
@Observable
final class CallsNow {
    static let shared = CallsNow()
    private(set) var cards: [CallCard] = []

    func set(_ cards: [CallCard]) {
        if self.cards != cards { self.cards = cards }
    }
}
