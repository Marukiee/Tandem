import AppKit
import Foundation
import Observation
import TandemCore
import TandemLogic

struct TransferItem: Identifiable, Equatable {
    enum State { case active, done, failed }

    let id: String
    let peer: String
    var name: String
    var done: UInt64
    var total: UInt64
    let incoming: Bool
    var state: State
    var location: String?
    var error: String?
    var started: Date
    var updated: Date
    /// Bytes per second, smoothed so the number does not jitter.
    var speed: Double = 0

    var fraction: Double {
        if total == 0 { return state == .done ? 1 : 0 }
        return min(1, Double(done) / Double(total))
    }
}

struct PairingState: Equatable {
    var uri: String?
    /// The same offer as eight digits that can be typed on the other device.
    var code: String?
    var expiresAt: Date?
    var joinedName: String?
    var error: String?
    var busy = false
}

@MainActor
@Observable
final class EngineModel {
    static let shared = EngineModel()

    var devices: [TandemDevice] = []

    /// The phone whose watch is shown. A watch talks to one phone at a time, but the phone it left still says it has one, only not
    /// connected: so the phone it is with now, else a phone that is connected, else the first that has one.
    var watchPhoneID: String? {
        let holders = devices.filter { $0.status.watch?.paired == true }
        return (holders.first { $0.online && $0.status.watch?.online == true } ?? holders.first { $0.online } ?? holders.first)?.id
    }

    var healthRecords: [TandemHealthRecord] = []
    /// The heart rate now of the watch of each phone, while this Mac asks for it (`watchHeartLive`), with when it came.
    var watchHeartNow: [String: HeartNow] = [:]
    var healthInsights: TandemHealthInsights?
    /// Made up records of the debug health window: with these, a range is summed from them instead of from what this Mac keeps.
    @ObservationIgnored var debugHealthRecords: [TandemHealthRecord]?
    // What was sent and received outlives the app, so an update (which restarts it) no longer
    // empties the Shared page.
    var transfers: [TransferItem] = EngineModel.loadStoredTransfers() {
        didSet { scheduleSaveTransfers() }
    }
    @ObservationIgnored private var saveTransfersTask: Task<Void, Never>?
    /// The last code that came in, and when, so the same one is copied and announced once.
    @ObservationIgnored private var lastCode: (code: String, key: String, at: Date)?
    var pairing = PairingState()
    var myName = EngineModel.savedName ?? Host.current().localizedName ?? "Mac"
    var myId = ""
    var ready = false
    var startError: String?
    var removedFromCircle = false
    var isOnline = true
    var hotspotStatus: HotspotStatus = .idle {
        didSet { if hotspotStatus != oldValue { HotspotLog.write("shows: \(hotspotStatus.logText)") } }
    }
    /// The phone `hotspotStatus` is about: the one asked, joined or in use. Two phones each with a hotspot both lit up as in use, and
    /// Stop on the other one went to the wrong phone (2026-11-25).
    var hotspotFor: String?
    /// A phone whose hotspot this Mac cannot join yet (new, renamed): the row in the panel. See `HotspotNotice`.
    var hotspotNotice: HotspotNotice?
    /// The phone whose page opens its hotspot setup when it is shown (the button of the row, the click on the notification).
    var hotspotSetupFor: String?
    /// A short message shown as a toast at the bottom of the window.
    var toast: String?
    /// What your phones have shown as notifications, newest first.
    var mirrored: [MirroredNotification] = []
    /// The icon a person picked for a device, by device id. A device without one uses its platform's.
    var deviceIcons: [String: String] = UserDefaults.standard.dictionary(forKey: "deviceIcons") as? [String: String] ?? [:]
    /// A received file the person asked to move to the Trash, waiting for a yes.
    var pendingTrash: TransferItem?

    nonisolated static let nameKey = "deviceName"
    /// The name the person chose in Settings. Without it the Mac's own name is used.
    nonisolated static var savedName: String? {
        UserDefaults.standard.string(forKey: nameKey).flatMap { $0.isEmpty ? nil : $0 }
    }

    @ObservationIgnored private var engine: TandemEngine?
    /// The battery notifications that are up, per device: true for full, false for almost empty. They go by themselves once they are
    /// no longer true (see `withdrawBatteryAlerts`).
    @ObservationIgnored private var batteryShown: [String: Bool] = [:]
    /// The settings other devices sent for a backup this Mac is making, by the id of the ask and then by device.
    @ObservationIgnored private var backupParts: [UInt64: [String: String]] = [:]
    /// The engine, for the pages that talk to the files of another device.
    var tandem: TandemEngine? { engine }
    /// Phones whose files are open as drives in Finder.
    let drives = DriveMount()
    @ObservationIgnored private var eventTask: Task<Void, Never>?
    @ObservationIgnored private var continuation: AsyncStream<TandemEvent>.Continuation?
    @ObservationIgnored private var clipboard: ClipboardMonitor?
    @ObservationIgnored private let network = NetworkWatcher()
    @ObservationIgnored private let power = PowerWatcher()
    @ObservationIgnored let injector = InputInjector()
    @ObservationIgnored private var statusTimer: Timer?
    @ObservationIgnored private var toastTask: Task<Void, Never>?
    @ObservationIgnored let hotspot = HotspotCoordinator()
    /// One look per phone that is away from the network, as for the computers below.
    @ObservationIgnored private var blePhones: [String: BleMessenger] = [:]
    /// Waits for other computers over Bluetooth, and looks for them: one `BleMessenger` for each computer that this Mac is the one to connect to.
    @ObservationIgnored let bleHub = BlePeripheralHub()
    @ObservationIgnored private var bleComputers: [String: BleMessenger] = [:]
    @ObservationIgnored private let outputMute = OutputMuteWatcher()

    // Music: what the phones play (with the time it was said, to count on from), their covers, and
    // what this Mac plays. One switch turns all of it off, in both directions.
    struct RemoteMedia {
        var players: [TandemMediaPlayer]
        var at: Date
    }
    var remoteMedia: [String: RemoteMedia] = [:]
    /// The device the Shared page is narrowed to, set by View all on a device page.
    var sharedDeviceFilter: String?
    var mediaArt: [UInt64: NSImage] = [:]
    /// The phone's music in the system's Now Playing, so the media keys and the apps that show what plays see it.
    let nowPlaying = SystemNowPlaying()
    var systemNowPlaying = UserDefaults.standard.object(forKey: "systemNowPlaying") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(systemNowPlaying, forKey: "systemNowPlaying")
            refreshNowPlaying()
        }
    }
    /// The phone's player that is worth showing: what plays comes before what is paused.
    var activePhonePlayer: (device: TandemDevice, player: TandemMediaPlayer)? {
        let all = devices
            .filter { reach(of: $0).reachable }
            .flatMap { device in visibleMedia(for: device.id).map { (device: device, player: $0) } }
        return all.first { $0.player.playing } ?? all.first
    }
    /// The phone the hotspot is asked of: see `HotspotRules.choosePhone`.
    var hotspotPhone: TandemDevice? { hotspotPhone(except: []) }

    /// The next phone to ask, leaving out the ones that were tried and could not do it. `automatic`: this Mac asks by itself (see
    /// `HotspotRules.choosePhone`).
    func hotspotPhone(except tried: Set<String>, automatic: Bool = false) -> TandemDevice? {
        // A phone that says it does not share its hotspot (switched off there, no SIM for data) is not asked.
        // Nor one that is inactive: Bluetooth would reach it, and nothing else may.
        let phones = devices.filter { $0.platform == .android && $0.status.hotspotShare != false && !InactiveLinks.shared.cutOff($0.id) }
        let profiles = HotspotProfiles.shared
        let candidates = phones.map { HotspotRules.Candidate(id: $0.id, reachable: reach(of: $0).reachable, complete: profiles.complete(for: $0.id)) }
        let chosen = HotspotRules.choosePhone(candidates, except: tried, automatic: automatic)
        return phones.first { $0.id == chosen }
    }

    /// What this Mac knows of each phone when it chooses one for the hotspot, for `HotspotLog`: whether it shares, how it is in reach,
    /// whether its hotspot is filled in here. Never the name of the hotspot or its password.
    var hotspotPhonesForLog: String {
        let profiles = HotspotProfiles.shared
        let phones = devices.filter { $0.platform == .android }
        guard !phones.isEmpty else { return "no phones" }
        return phones.map { phone in
            let shares = phone.status.hotspotShare.map { $0 ? "yes" : "no" } ?? "unknown"
            let reach = phone.online ? "network" : phone.ble ? "Bluetooth link" : bleNearby.contains(phone.id) ? "Bluetooth beacon" : "none"
            let filled = profiles.complete(for: phone.id) ? "yes" : "no"
            return "\(phone.name) (shares: \(shares), in reach: \(reach), filled in: \(filled))"
        }.joined(separator: "; ")
    }
    /// The colour of each cover, for the wash behind its player.
    var mediaTint: [UInt64: NSColor] = [:]
    /// The phones whose Bluetooth beacon is in range right now. Not a link: it says the phone is there to ask for its
    /// hotspot, and that a link can follow.
    var bleNearby: Set<String> = []
    let macMedia = MacMedia()

    /// Where this Mac's sound goes: to a phone, as its speaker, or nowhere special.
    enum SpeakerState: Equatable {
        case off
        case starting(String)
        case on(String)
        case failed(String)

        var device: String? {
            switch self {
            case let .starting(id), let .on(id): id
            default: nil
            }
        }
    }
    var speaker: SpeakerState = .off
    /// The phones the person switched off as a speaker. Every other phone is offered as a sound output, all the
    /// time, and plays the Mac's sound only while that output is the one chosen.
    var speakerOff = Set(UserDefaults.standard.stringArray(forKey: "speakerOffPhones") ?? [])
    let speakerDevices = SpeakerDevices()
    /// The sound is going to a phone because its output was chosen in the system, not from a button here.
    @ObservationIgnored private var speakerViaOutput = false
    @ObservationIgnored private var tap: (any SoundCapture)?
    @ObservationIgnored private var speakerStream: UInt8 = 0
    /// The device that looks at this Mac's screen and asked for its sound.
    @ObservationIgnored private var screenSoundTo: String?
    @ObservationIgnored private var speakerStartedAt = Date.distantPast
    @ObservationIgnored private var speakerWatch: Task<Void, Never>?
    /// Universal Call: a call on a phone played here, and this Mac's microphone sent into it.
    @ObservationIgnored private let universalCallAudio = UniversalCallAudio()
    var mediaShare = UserDefaults.standard.object(forKey: "mediaShare") as? Bool ?? true {
        didSet {
            UserDefaults.standard.set(mediaShare, forKey: "mediaShare")
            mediaSettingChanged()
        }
    }
    @ObservationIgnored private var bleWatch: Task<Void, Never>?
    /// The covers already sent to each phone, by key.
    @ObservationIgnored private var coversSent: [String: Set<UInt64>] = [:]
    /// Where a sent file came from, by offer and number, so a finished transfer can be opened later (the core reports no location for
    /// outgoing files), and the zips of folders, removed once they are sent.
    @ObservationIgnored private var outgoing = OutgoingFiles()

    var isTransferring: Bool { transfers.contains { $0.state == .active } }
    var onlineCount: Int { devices.filter(\.online).count }
    /// "2 of 3 connected", for the sidebar and the menu bar panel.
    var connectionSummary: String {
        String(localized: "\(onlineCount) of \(devices.count) connected")
    }

    func device(_ id: String) -> TandemDevice? { devices.first { $0.id == id } }

    // MARK: Lifecycle

    func start() {
        guard engine == nil else { return }
        Notifier.shared.setUp()
        wireNotifier()
        injector.onPermissionNeeded = { [weak self] in
            self?.showToast(String(localized: "Allow Tandem to control this Mac in System Settings, under Accessibility"))
        }

        let directory = Self.supportDirectory()
        let config = TandemConfig(
            dataDir: directory.path,
            deviceName: myName,
            platform: .macOs,
            model: Self.modelIdentifier(),
            appVersion: Bundle.main.appVersion,
            port: 47820,
            enableMdns: true,
            caps: ["clipboard", "share", "notify", "call", "input", "battery", "hotspot", "media", "screen.view", "screen.extend.view", "camera.view", "ble.link", "side.listen", "audio.play", "pointer.ping", "pointer.ready", "ring", "wifi.share", "wifi.join", "sms.view", "focus.share", "focus.follow", "audio.send"] + ScreenHost.shared.capabilities()
        )

        let (stream, continuation) = AsyncStream.makeStream(of: TandemEvent.self)
        self.continuation = continuation
        let sink = EventForwarder(continuation: continuation)

        eventTask = Task { [weak self] in
            for await event in stream {
                guard let self else { return }
                self.handle(event)
            }
        }

        Task.detached(priority: .userInitiated) { [weak self] in
            tandemInitLogging(verbose: false)
            do {
                let engine = try TandemEngine.start(config: config, vault: FileVault(), files: MacFiles(), sink: sink)
                await self?.engineStarted(engine)
            } catch {
                await self?.engineFailed(error)
            }
        }
    }

    func stop() async {
        ScreenHost.shared.shutdown()
        KeepAwake.shared.shutdown()
        ShareTargets.shared.update(devices, running: false)
        await drives.ejectAll(engine: engine)
        FilesInFinder.shared.stopAll(engine: engine)
        injector.releaseAll()
        clipboard?.stop()
        outputMute.stop()
        network.stop()
        power.stop()
        statusTimer?.invalidate()
        continuation?.finish()
        await engine?.shutdown()
        engine = nil
    }

    private func engineStarted(_ engine: TandemEngine) {
        self.engine = engine
        engine.serveNotify(dataDir: Self.supportDirectory().path)
        Self.offerUsualFolders(engine)
        // This app shows the queue (P3b), so files sent to a device that is away may wait for it.
        engine.setQueueOffline(on: true)
        myId = engine.id()
        myName = engine.name()
        // A name chosen in Settings wins over whatever the engine kept.
        if let saved = Self.savedName, saved != myName {
            myName = saved
            Task { try? await engine.renameSelf(name: saved) }
        }
        ready = true
        refreshDevices()
        refreshHealth()
        HalfwayTransfers.shared.refresh()
        UnderwayTransfers.shared.refresh()
        FeatureReport.start()
        LocalNetwork.start()

        let monitor = ClipboardMonitor { [weak self] text, isURL in
            self?.localClipboardChanged(text, isURL: isURL)
        }
        monitor.onFilesOrPicture = { ClipboardFiles.shared.copied($0) }
        clipboard = monitor
        monitor.setActive(devices.contains { $0.online || $0.ble })

        network.onChange = { [weak self] in
            guard let self else { return }
            self.isOnline = self.network.isOnline
            self.engine?.networkChanged()
            self.hotspot.networkChanged(online: self.network.isOnline)
            self.pushStatus()
        }
        network.start()
        // The network often looks the same after a wake, and the others have long given up on this Mac: it tries them now.
        _ = NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.engine?.wokeFromSleep() }
        }

        hotspot.attach(model: self)
        LiveManager.shared.attach(engine: engine)
        VirtualCamera.shared.start()
        ScreenHost.shared.attach(engine: engine, model: self)
        KeepAwake.shared.onChange = { awake in
            Task { await engine.updateStatus(status: TandemStatus(battery: nil, network: nil, hotspot: nil, dnd: nil, locked: nil, freeStorage: nil, asleep: nil, wakeMac: nil, muted: nil, awake: awake)) }
        }
        KeepAwake.shared.start()
        engine.setAudioSink(sink: PhoneSound.shared.sink)
        PointerShare.shared.start()
        FocusShare.shared.start(engine: engine)
        QuickShare.shared.startIfWanted()
        startBleWatch()
        WifiShare.shared.start(engine: engine)
        observeSleep()
        startMedia()
        speakerDevices.onSelect = { [weak self] phone, uid in self?.outputChosen(phone: phone, uid: uid) }
        power.onChange = { [weak self] in self?.pushStatus() }
        power.start()
        // The mute button of a phone follows this Mac, whoever pressed it.
        outputMute.start { [weak self] muted in
            guard let muted else { return }
            Task { @MainActor in
                guard let engine = self?.engine else { return }
                await engine.updateStatus(status: TandemStatus(battery: nil, network: nil, hotspot: nil, dnd: nil, locked: nil, freeStorage: nil, asleep: nil, wakeMac: nil, muted: muted))
            }
        }
        // Whether this Mac is locked, the moment it changes: a phone that types its password moves the picture to the field for it, and
        // the Lock button of a phone says Locked. As Linux says it.
        for (name, locked) in [("com.apple.screenIsLocked", true), ("com.apple.screenIsUnlocked", false)] {
            DistributedNotificationCenter.default().addObserver(forName: Notification.Name(name), object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let engine = self?.engine else { return }
                    var status = TandemStatus(battery: nil, network: nil, hotspot: nil, dnd: nil, locked: nil, freeStorage: nil, asleep: nil, wakeMac: nil, muted: nil)
                    status.locked = locked
                    Task { await engine.updateStatus(status: status) }
                }
            }
        }
        pushStatus()
        statusTimer = Timer.scheduledTimer(withTimeInterval: 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.pushStatus() }
        }
        statusTimer?.tolerance = 15
    }

    private func engineFailed(_ error: Error) {
        startError = error.localizedDescription
    }

    private func wireNotifier() {
        let notifier = Notifier.shared
        notifier.onFileAction = { path in
            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
        }
        CallWindow.shared.onAction = { [weak self] device, call, action in
            guard let self else { return }
            Task { try? await self.engine?.callAction(target: device, id: call, action: action) }
            // The microphone opens when the phone says it reads the call (`callAudioStart`), and closes at once when the call goes back
            // or ends here, before the phone has answered.
            switch action {
            case .universalCallStop, .hangup, .reject, .rejectWithMessage:
                if self.universalCallAudio.device == device { self.universalCallAudio.stop() }
            default: break
            }
        }
        notifier.onMirrorAction = { [weak self] device, key, button, reply, dismiss in
            Task { try? await self?.engine?.notificationAction(target: device, key: key, button: button, reply: reply, dismiss: dismiss) }
        }
        notifier.onMirrorClick = { [weak self] device, key, appId, appName in
            NotificationClicks.shared.click(appId: appId, appName: appName) {
                Task { try? await self?.engine?.notificationAction(target: device, key: key, button: "", reply: nil, dismiss: false) }
            }
        }
        notifier.onCopyCode = { [weak self] code in self?.copyCode(code) }
    }

    /// Puts a verification code on the clipboard, marked as secret so no clipboard history keeps it. The code is never
    /// written to a log.
    private func putOnClipboard(_ code: String) {
        if let clipboard {
            clipboard.applyConcealed(code)
        } else {
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            pasteboard.setString(code, forType: .string)
        }
    }

    /// The Copy code button of a notification or of the list: copies and says so, also when no window is open.
    func copyCode(_ code: String) {
        putOnClipboard(code)
        FloatingToast.show(String(localized: "Code \(code) copied"), symbol: "key.fill")
    }

    private struct StoredTransfer: Codable {
        var id: String, peer: String, name: String, size: UInt64, incoming: Bool, failed: Bool
        var location: String?, error: String?, at: Date
    }

    nonisolated private static var transfersFile: URL { supportDirectory().appendingPathComponent("transfers.json") }

    nonisolated static func loadStoredTransfers() -> [TransferItem] {
        guard let data = try? Data(contentsOf: transfersFile),
              let stored = try? JSONDecoder().decode([StoredTransfer].self, from: data) else { return [] }
        return stored.map {
            TransferItem(
                id: $0.id, peer: $0.peer, name: $0.name, done: $0.size, total: $0.size, incoming: $0.incoming,
                state: $0.failed ? .failed : .done, location: $0.location, error: $0.error, started: $0.at, updated: $0.at
            )
        }
    }

    /// Debounced, because progress updates arrive many times a second. Only finished items are kept.
    private func scheduleSaveTransfers() {
        saveTransfersTask?.cancel()
        saveTransfersTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(600))
            guard !Task.isCancelled, let self else { return }
            let stored = self.transfers.filter { $0.state != .active }.prefix(60).map {
                StoredTransfer(id: $0.id, peer: $0.peer, name: $0.name, size: $0.total, incoming: $0.incoming,
                               failed: $0.state == .failed, location: $0.location, error: $0.error, at: $0.updated)
            }
            if let data = try? JSONEncoder().encode(Array(stored)) { try? data.write(to: Self.transfersFile, options: .atomic) }
        }
    }

    nonisolated static func supportDirectory() -> URL {
        let directory = AppIdentity.dataDirectory()
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory
    }

    nonisolated static func modelIdentifier() -> String? {
        var size = 0
        sysctlbyname("hw.model", nil, &size, nil, 0)
        guard size > 0 else { return nil }
        var buffer = [CChar](repeating: 0, count: size)
        sysctlbyname("hw.model", &buffer, &size, nil, 0)
        return String(cString: buffer)
    }

    // MARK: Events

    /// A table a spreadsheet can open. The phone has the same button; importing is only for a phone, which has Health Connect.
    func exportHealth() {
        guard let engine else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.commaSeparatedText]
        panel.nameFieldStringValue = "tandem-health.csv"
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try engine.healthExportCsv(utcOffsetMinutes: Int32(TimeZone.current.secondsFromGMT() / 60)).write(to: url, atomically: true, encoding: .utf8)
            showToast(String(localized: "Saved"))
        } catch {
            showToast(error.localizedDescription)
        }
    }

    /// The `count` days that end with the day of `until`, with their sums, from every record this Mac keeps: a week further back, or a
    /// month for a calendar.
    func healthRange(until: Date, count: Int) -> TandemHealthRange? {
        if let records = debugHealthRecords {
            return healthRangeFor(
                records: records, untilMs: UInt64(max(0, until.timeIntervalSince1970) * 1000), count: UInt32(max(1, count)),
                utcOffsetMinutes: Int32(TimeZone.current.secondsFromGMT() / 60)
            )
        }
        return engine?.healthRange(
            untilMs: UInt64(max(0, until.timeIntervalSince1970) * 1000), count: UInt32(max(1, count)),
            utcOffsetMinutes: Int32(TimeZone.current.secondsFromGMT() / 60)
        )
    }

    func refreshHealth() {
        healthRecords = engine?.healthRecords() ?? []
        healthInsights = engine?.healthInsights(utcOffsetMinutes: Int32(TimeZone.current.secondsFromGMT() / 60))
    }

    private static let deviceOrderKey = "deviceOrder"

    /// The devices in the order they had before, from one start to the next. The core puts the connected ones first, and at a start they
    /// connect one by one, so every row jumped about (2026-11-25). A new device goes at the end, a removed one leaves the order.
    static func inKeptOrder(_ devices: [TandemDevice]) -> [TandemDevice] {
        let defaults = UserDefaults.standard
        let kept = defaults.stringArray(forKey: deviceOrderKey) ?? []
        let order = DeviceOrder.merge(kept: kept, current: devices.map(\.id))
        if order != kept { defaults.set(order, forKey: deviceOrderKey) }
        let rank = Dictionary(uniqueKeysWithValues: order.enumerated().map { ($1, $0) })
        return devices.sorted { (rank[$0.id] ?? .max) < (rank[$1.id] ?? .max) }
    }

    /// Whether each phone shares its hotspot, as it last said (see `HotspotRules.shares`).
    private static let hotspotShareKey = "hotspotShareByPhone"

    /// The phones with whether they share their hotspot filled in from before a restart, until they say it again.
    private static func withKeptHotspotShare(_ devices: [TandemDevice]) -> [TandemDevice] {
        let defaults = UserDefaults.standard
        let kept = defaults.dictionary(forKey: hotspotShareKey) as? [String: Bool] ?? [:]
        let phones = devices.filter { $0.platform == .android }
        let known = HotspotRules.shares(said: Dictionary(uniqueKeysWithValues: phones.map { ($0.id, $0.status.hotspotShare) }), kept: kept)
        if known != kept { defaults.set(known, forKey: hotspotShareKey) }
        return devices.map { device in
            guard device.platform == .android, device.status.hotspotShare == nil, let share = known[device.id] else { return device }
            var device = device
            device.status.hotspotShare = share
            return device
        }
    }

    func refreshDevices() {
        guard let engine else { return }
        let refusing = Set(devices.filter { $0.online && !Self.takesPointer($0) }.map(\.id))
        // An inactive device, and every device while this Mac is inactive, is shown as away (see `InactiveLinks`).
        let links = InactiveLinks.shared.apply(engine.devices(), thisMacInactive: engine.isInactive(id: myId))
        // Every open or hidden view that shows a device is redone when this is set, also when nothing changed.
        let fresh = Self.withKeptHotspotShare(Self.inKeptOrder(links.devices))
        if fresh != devices { devices = fresh }
        linksChanged(links.change)
        // What was filled in for the hotspot before there was one for each phone goes to the first phone, as soon as there is one.
        if let first = fresh.first(where: { $0.platform == .android }) { HotspotProfiles.shared.adoptLegacy(by: first.id) }
        PointerShare.shared.circleChanged(Set(fresh.map(\.id)))
        // A phone that was there and just turned on taking this Mac's mouse (its switch or its tile) has its side measured now. One that
        // only came back is checked as a device that connects.
        for device in devices where Self.takesPointer(device) && refusing.contains(device.id) { SideWatch.shared.pointerAllowed(device.id) }
        clipboard?.setActive(devices.contains { $0.online || $0.ble })
        ScreenshotSender.shared.refresh()
        reconcileSpeakerDevices()
        refreshNowPlaying()
        PhoneSpotlight.shared.devicesChanged(devices, engine: engine)
        FilesInFinder.shared.devicesChanged(devices, engine: engine)
        ShareTargets.shared.update(devices)
        // The core says nothing new of a device that stayed connected and is active again: what a connection starts with is done now.
        for id in links.change.opened where device(id)?.online == true { handle(.connected(id: id)) }
        withdrawBatteryAlerts()
    }

    /// Almost empty and now on the charger, or full and unplugged: the notification says something that is no longer so, and goes.
    private func withdrawBatteryAlerts() {
        guard !batteryShown.isEmpty else { return }
        for device in devices {
            guard let full = batteryShown[device.id], let charging = device.status.battery?.charging, full != charging else { continue }
            batteryShown[device.id] = nil
            Notifier.shared.remove(id: "battery.\(device.id)")
        }
    }

    /// The first time: Downloads, Documents and Desktop are offered to the other devices, as a phone offers its storage, so "Browse files"
    /// is not empty. The core starts a computer with nothing offered; Settings shows what is offered and changes it. Only once, and only
    /// when nothing was chosen.
    private static func offerUsualFolders(_ engine: TandemEngine) {
        let key = "usualFoldersOffered"
        guard !UserDefaults.standard.bool(forKey: key) else { return }
        var policy = engine.fileDefaultPolicy()
        if policy.shares.isEmpty {
            policy.shares = tandemDefaultShares()
            guard (try? engine.setFileDefaultPolicy(policy: policy)) != nil else { return }
        }
        UserDefaults.standard.set(true, forKey: key)
    }

    private static func takesPointer(_ device: TandemDevice) -> Bool {
        device.online && device.features.contains { $0.id == "pointer" && $0.ready }
    }

    private func handle(_ event: TandemEvent) {
        InsertFromPhone.shared.observe(event)
        switch event {
        case .healthChanged:
            refreshHealth()
        case .transfersChanged:
            UnderwayTransfers.shared.refresh()
        case .devicesChanged, .connected, .disconnected, .circleChanged:
            refreshDevices()
            if case .disconnected = event { UnderwayTransfers.shared.refresh(soon: true) }
            // Connected, but nothing may go over it: what a connection starts with waits until it is active again.
            if case let .connected(id) = event, InactiveLinks.shared.cutOff(id) { break }
            if case let .connected(id) = event {
                HalfwayTransfers.shared.refresh()
                CallWindow.shared.phoneReachable(id, true)
                hotspot.deviceConnected(id)
                PointerShare.shared.announce(to: id)
                SideWatch.shared.connected(id)
            }
            // A phone that drops while a button is held must not leave it held here.
            if case let .disconnected(id) = event {
                CallWindow.shared.phoneReachable(id, false)
                CallWindow.shared.universalCall(device: id, on: false)
                if universalCallAudio.device == id { universalCallAudio.stop() }
                injector.sourceDisconnected(id)
                PointerShare.shared.deviceGone(id)
                PhoneSound.shared.stop(device: id)
                PhoneMicrophone.shared.phoneGone(id)
                remoteMedia[id] = nil
                coversSent[id] = nil
                watchHeartNow[id] = nil
                refreshNowPlaying()
                // The output stays chosen: with the phone gone the sound plays on this Mac, and it moves to the phone
                // again by itself when the phone is back (below), which is also what happens after the Mac sleeps.
                if speaker.device == id {
                    stopSpeaker(tellPhone: false, state: .off)
                    speakerDevices.phoneGone(id)
                    if device(id)?.platform == .android {
                        showToast(String(localized: "Your phone disconnected, so the sound plays on this Mac until it is back"))
                    } else {
                        showToast(String(localized: "\(device(id)?.name ?? String(localized: "that device")) disconnected, so the sound plays on this Mac again"))
                    }
                }
            }
            // A phone that just connected knows nothing of what this Mac plays.
            if case let .connected(id) = event, device(id)?.platform == .android {
                coversSent[id] = nil
                publishMedia(only: [id])
            }
            // Its output is the chosen one and the sound is not on it: it was away, and is back.
            if case let .connected(id) = event, speakerDevices.selectedPhone == id, speaker.device != id { startSpeaker(on: id) }
            if case let .connected(id) = event { speakerDevices.phoneBack(id) }

        case let .paired(id):
            refreshDevices()
            pairing.joinedName = device(id)?.name ?? String(localized: "New device")

        case .removedFromCircle:
            removedFromCircle = true

        case let .selfRenamed(name):
            // Another device named this Mac (R-I33): kept as its own name, or the next launch would bring the old one back.
            UserDefaults.standard.set(name, forKey: Self.nameKey)
            myName = name

        case let .clipboard(from, text, _):
            let name = device(from)?.name ?? "?"
            // Before the pasteboard changes, so the history knows it came from the device and not from the app in front.
            recordIncoming(text, from: from)
            clipboard?.apply(text)
            showToast(String(localized: "Clipboard from \(name)"))

        case let .shareText(from, text, isUrl, open):
            // Only a web link opens by itself: another kind could start an app or a file on this Mac.
            if open, isUrl, let url = URL(string: text), ["http", "https"].contains(url.scheme?.lowercased()) {
                // The link opens, and it also stays on the clipboard (and in its history) to paste it somewhere else.
                recordIncoming(text, from: from)
                clipboard?.apply(text)
                NSWorkspace.shared.open(url)
                let name = device(from)?.name ?? "?"
                showToast(String(localized: "Link from \(name) opened and copied"))
            } else {
                recordIncoming(text, from: from)
                clipboard?.apply(text)
                let name = device(from)?.name ?? "?"
                showToast(String(localized: "Text from \(name) is on your clipboard"))
            }

        case let .shareOffered(from, offer, origin, items):
            UnderwayTransfers.shared.refresh()
            // The answer to "Insert from phone" is taken without asking and has its own panel.
            if InsertFromPhone.shared.owns(offer: offer) { break }
            // Files dropped on the edge by the computer that shares its pointer with this one: taken at once, and put where the drop was.
            if case .drag = origin, DragLanding.shared.take(offer: offer, from: from, count: items.count) { break }
            // A picture or files copied on a device that shares the clipboard with this Mac: on the pasteboard, without asking.
            if case .clipboard = origin, ClipboardFiles.shared.take(offer: offer, from: from, size: items.reduce(0) { $0 + $1.size }) { break }
            if let device = device(from), !device.autoAccept {
                Notifier.shared.post(
                    id: "offer.\(from)",
                    title: String(localized: "\(device.name) wants to send \(items.count) file(s)"),
                    body: items.map(\.name).joined(separator: ", ")
                )
            }

        case let .progress(offer, index, peer, incoming, name, done, total):
            UnderwayTransfers.shared.refresh(soon: true)
            updateTransfer(offer: offer, index: index, peer: peer, incoming: incoming, name: name, done: done, total: total)

        case let .finished(offer, index, peer, incoming, name, size, location, error):
            UnderwayTransfers.shared.refresh()
            // Taken by a drop on the edge or by the clipboard: those say it themselves, but the row its progress made must still go, or it
            // stood at full forever next to the finished file (seen 2026-11-02 with screenshots from the phone).
            // A transfer that waited for an answer can end without one: the sender stopped it, or it expired.
            if incoming, !HalfwayTransfers.shared.waiting.isEmpty { HalfwayTransfers.shared.refresh() }
            if incoming, HalfwayTransfers.shared.swallows(offer: offer, from: peer) { break }
            if incoming, DragLanding.shared.finished(offer: offer, from: peer, name: name, location: location, error: error)
                || ClipboardFiles.shared.finished(offer: offer, from: peer, location: location, error: error) {
                transfers.removeAll { $0.id == transferID(offer: offer, index: index, incoming: incoming) }
                break
            }
            // A file with the drag origin that nobody took for a drop (accepted by hand, or the app started again meanwhile) is in the
            // folder that is swept after a day: it goes to the downloads, where a file that came in belongs.
            finishTransfer(offer: offer, index: index, peer: peer, incoming: incoming, name: name, size: size, location: incoming ? location.map(DragLanding.rescue) : location, error: error)

        case let .notification(from, notification):
            let deviceName = device(from)?.name ?? "Phone"
            // The phone looks for the code (with the core's function) and sends it along.
            let code = notification.otp
            // Notifications of that device turned off here are not shown, but a code is still copied: that has its own switch.
            let shown = device(from)?.notificationsEnabled ?? true
            // The same code can come twice: from the notification of the messages app and from the message itself (see SmsBridge).
            let again = code != nil && lastCode?.code == code && Date().timeIntervalSince(lastCode?.at ?? .distantPast) < 120
            // The phone sends a code a few times, because it cannot tell a dead link from a live one. The first one counts.
            let repeated = again && lastCode?.key == notification.key
            if let code { lastCode = (code, notification.key, Date()) }
            if let code, !again, UserDefaults.standard.object(forKey: "copyCodes") as? Bool ?? true {
                putOnClipboard(code)
                showToast(String(localized: "Code \(code) copied"))
                if shown { Notifier.shared.postCodeCopied(code: code, deviceName: deviceName, key: notification.key) }
            }
            // A code that came for its own switch only: the notifications of that app are off on the phone.
            guard shown, !repeated, !notification.codeOnly else { return }
            Notifier.shared.postMirrored(device: from, deviceName: deviceName, notification: notification, code: code)
            remember(notification, from: from, deviceName: deviceName, code: code)

        case let .appIcon(_, appId, png):
            PhoneAppIcons.shared.store(appId: appId, png: png)

        case let .notificationRemoved(from, key):
            Notifier.shared.remove(id: "mirror.\(from).\(key)")
            mirrored.removeAll { $0.device == from && $0.key == key }

        case let .call(from, call):
            CallWindow.shared.received(call, from: from, deviceName: device(from)?.name ?? "Phone")
            CallPause.shared.call(call.state, on: from)
            // A call that ended on the phone ends Universal Call here too.
            if call.state == .ended || call.state == .missed, universalCallAudio.device == from { universalCallAudio.stop() }
            // A call this phone makes rings here until the other side answers.
            if universalCallAudio.device == from { universalCallAudio.ringback = call.state == .dialing }

        case let .input(from, input):
            if PointerShare.shared.controlled(input, from: from) { break }
            // "Never" for control of this Mac goes for the trackpad and keyboard of a phone too.
            if (try? tandem?.mediaPolicy(id: from))?.control == .never { break }
            injector.handle(input, from: from)

        case let .pointerShare(from, message):
            PointerShare.shared.received(message, from: from)

        case let .tailscaleNeeded(id):
            TailscaleAuto.shared.needed(for: id)

        case let .hotspot(from, message):
            hotspot.handle(from: from, message: message)

        case let .mediaPlayers(from, players):
            guard mediaShare else { return }
            remoteMedia[from] = RemoteMedia(players: players, at: Date())
            refreshNowPlaying()

        case let .mediaArt(_, key, jpeg):
            guard mediaShare, let image = NSImage(data: jpeg) else { return }
            mediaArt[key] = image
            if let tint = Self.averageColor(of: image) { mediaTint[key] = tint }
            refreshNowPlaying()
            // The newest few are all that is ever on screen.
            if mediaArt.count > 24 {
                // Never one that a player still shows, or its cover would blink away.
                let inUse = Set(remoteMedia.values.flatMap { $0.players.map(\.art) })
                if let old = mediaArt.keys.first(where: { $0 != key && !inUse.contains($0) }) {
                    mediaArt.removeValue(forKey: old)
                    mediaTint.removeValue(forKey: old)
                }
            }

        case let .mediaCommand(_, player, action, position):
            guard mediaShare, let action else { return }
            if action == .volumeUp || action == .volumeDown {
                OutputVolume.step(up: action == .volumeUp)
                return
            }
            macMedia.perform(action, player: player, positionMs: position) { [weak self] outcome in
                if outcome == .notAllowed {
                    self?.showToast(String(localized: "Allow Tandem to control Spotify and Music in System Settings, under Privacy and Security, Automation"))
                }
            }

        case let .audioStart(from, stream, sampleRate, channels):
            // Another device that wants its sound to play here.
            PhoneSound.shared.start(from: from, name: device(from)?.name ?? "?", stream: stream, sampleRate: sampleRate, channels: channels, engineModel: self)

        case let .audioStop(from, stream):
            // From the device this Mac sends its sound to, a stop is a no to that; from any other, its own sound ends.
            guard speaker.device == from, stream == speakerStream else {
                PhoneSound.shared.stopped(device: from, stream: stream)
                return
            }
            let phone = device(from)?.platform == .android
            let name = device(from)?.name ?? String(localized: "that device")
            // A stop right after the start is a no: the device does not allow it. Later it is the person
            // pressing Stop there, or another app taking the speaker.
            if Date().timeIntervalSince(speakerStartedAt) < 3 {
                let text = phone ? String(localized: "Your phone does not allow this. Turn on Speaker for your other devices in the settings of Tandem on your phone.")
                    : String(localized: "\(name) does not play sound from other devices. Turn it on in Tandem there.")
                stopSpeaker(tellPhone: false, state: .failed(text))
                // Tandem Speaker plays nowhere else: the sound goes back to the Mac.
                speakerDevices.leaveTandemSpeaker()
                // A phone says it on the row of its page; a computer has no such row.
                if !phone { showToast(text) }
            } else {
                stopSpeaker(tellPhone: false, state: .off)
                speakerDevices.leaveTandemSpeaker()
                showToast(phone ? String(localized: "Your phone stopped playing the sound") : String(localized: "\(name) stopped playing the sound"))
            }

        case let .mediaStarted(peer, _, kind, role):
            // A screen of another device opens here: its sound comes along when that is the choice, or after a question with headphones in.
            if role == .viewer, kind == .screen { ScreenSound.viewStarted(peer) }

        case let .mediaEnded(peer, _, _, role, _):
            if role == .viewer { ScreenSound.viewEnded(peer) }
            // The device that looked at this Mac and had its sound is gone: the sound stops too.
            if role == .host, screenSoundTo == peer, speaker.device == peer {
                stopSpeaker(tellPhone: true, state: .off)
                screenSoundTo = nil
            }

        case let .soundRequested(from, on):
            // A device that looks at this Mac's screen wants its sound, or no longer.
            if on {
                screenSoundTo = from
                startSpeaker(on: from, forScreen: true)
            } else if speaker.device == from {
                stopSpeaker(tellPhone: true, state: .off)
                screenSoundTo = nil
            }

        case .btSpeakerRequested, .btSpeakerState, .micRequested:
            // A Mac cannot be the Bluetooth speaker of a phone (A2DP sink) and does not say `audio.bt_sink`, so no phone asks it.
            break

        case .notificationAction, .callAction, .dial, .captureRequested, .captureCancelled,
             .mediaRequested, .mediaBitrate:
            // The windows of the live video hear about their sessions from the core directly (see LiveManager).
            break

        case let .sideListen(from, id, quiet):
            // Another computer plays its sound to find out on which side of it this Mac stands: listen, and say what was heard.
            if let engine { SideListener.listen(from: from, id: id, quiet: quiet, engine: engine) }

        case .sideReady, .sideHeard:
            // Read by `sideStart` itself.
            break

        case let .sms(from, msg):
            MessagesStore.shared.handle(from: from, event: msg)
        case let .focus(_, origin, on, _):
            FocusShare.shared.follow(origin: origin, on: on)

        case let .openSettings(from, page):
            // Another device of the person shows what this Mac is missing and was asked to open the place where it is turned on.
            FeatureReport.open(page)
            let name = device(from)?.name ?? String(localized: "Another device")
            if page.hasPrefix(FeatureReport.switchPage) {
                Notifier.shared.post(id: "open-settings", title: String(localized: "\(name) turned something on"), body: page == FeatureReport.switchPage + "focus" ? String(localized: "Focus on all your devices") : "")
            } else {
                Notifier.shared.post(id: "open-settings", title: String(localized: "\(name) opened a setting"), body: String(localized: "Turn on Tandem here, then go back to \(name)."))
            }

        case let .backupAsked(from, id):
            // Another device of the person makes a backup of all devices: it gets this Mac's preferences, never its identity.
            if let engine {
                let settings = SettingsBackup.entryJSON(myId: myId)
                Task { try? await engine.answerBackup(target: from, id: id, settings: settings) }
            }

        case let .backupPart(from, id, settings):
            backupParts[id]?[from] = settings

        case let .sideMoved(from):
            // A phone was picked up and put down again: when it is a second screen here, or sits next to this screen, its side is found
            // again, quietly, and only said when it changed.
            SideWatch.shared.moved(from)

        case let .mediaQuality(peer, _, poor):
            // Only said when the link got poor: it is good again without a word.
            if poor {
                let name = device(peer)?.name ?? String(localized: "that device")
                FloatingToast.show(String(localized: "Poor connection to \(name), the picture may stutter"), symbol: "wifi.exclamationmark")
            }

        case let .mediaOffered(from, kind, facing, extend):
            LiveManager.shared.handleOffer(from: from, kind: kind, facing: facing, extend: extend)

        case let .ring(from, on):
            FindThisMac.shared.ring(from: from, on: on)

        case let .watchHeartNow(from, bpm):
            watchHeartNow[from] = bpm > 0 ? HeartNow(bpm: Int(bpm), at: .now) : nil

        // Only a phone has a watch.
        case .ringWatch, .watchHeartLive, .renameWatch, .unpairWatch, .setWatchSettings, .startWatchMouse, .stopWatchMouse:
            break

        case let .keepAwake(from, on):
            KeepAwake.shared.setFromAfar(on, by: device(from)?.name ?? String(localized: "A device"))

        case .unlock:
            // This Mac is unlocked from inside a session, through Screen Sharing (`ScreenHost`), not with this message.
            break

        case .lock:
            ScreenLock.lockNow()

        case .refused:
            // Shown once the page Circle is chosen (P6).
            break

        case .soundMode:
            // A computer has no ringer: only a phone offers this in its status.
            break

        case let .batteryAlert(from, level, full):
            // Settings, General: "Battery alerts", on unless turned off.
            guard UserDefaults.standard.object(forKey: "batteryAlerts") as? Bool ?? true, let name = device(from)?.name else { return }
            Notifier.shared.post(
                id: "battery.\(from)",
                title: full ? String(localized: "\(name) is fully charged") : String(localized: "\(name) is almost empty"),
                body: full ? String(localized: "You can unplug it.") : String(localized: "\(Int(level))% left. Time to charge it.")
            )
            batteryShown[from] = full

        case let .ringing(from, on):
            FindOthers.shared.reported(from, on: on)
            // A phone that says it stopped (on the phone itself) turns the Find phone button back.
            if !on { ringing.remove(from) }
        case let .wifi(from, message):
            WifiShare.shared.handle(from: from, message: message)
        case let .callAudioStart(from, stream, sampleRate):
            guard stream == PhoneSound.callVoiceStream else { return }
            // Universal Call runs: the phone reads the call. Its sound plays here and this Mac's microphone goes into the call, in one
            // engine so macOS takes out the echo.
            guard let engine else { return }
            universalCallAudio.start(id: from, sampleRate: sampleRate, engine: engine, started: { [weak self] in
                guard let self else { return }
                CallWindow.shared.universalCall(device: from, on: true)
                universalCallAudio.ringback = CallWindow.shared.isDialing(device: from)
                FloatingToast.show(String(localized: "Universal Call: the call plays on this Mac"), symbol: "laptopcomputer.and.arrow.down")
            }, refused: { [weak self] in
                FloatingToast.show(
                    String(localized: "Universal Call needs the microphone. Allow Tandem in System Settings, under Privacy and Security, Microphone."),
                    symbol: "mic.slash.fill"
                )
                Task { try? await self?.engine?.sendCallAudioStop(target: from, stream: stream, reason: nil) }
            })
        case let .callAudioStop(from, stream, reason):
            // Per stream: the end of a call must not cut off other sound of the same phone.
            PhoneSound.shared.stopped(device: from, stream: stream)
            if stream == PhoneSound.callMicStream {
                // The phone plays the call here but cannot take this Mac's microphone into it; its own stays on. Then the call only
                // plays here, without the microphone and so without the need to take out an echo.
                if universalCallAudio.device == from {
                    let rate = universalCallAudio.sampleRate
                    universalCallAudio.stop()
                    PhoneSound.shared.start(from: from, name: device(from)?.name ?? "?", stream: PhoneSound.callVoiceStream, sampleRate: rate, channels: 1, engineModel: self)
                }
                if reason == "listen" {
                    FloatingToast.show(
                        String(localized: "Universal Call: the call plays on this Mac. This phone cannot take the Mac's microphone, so talk into the phone."),
                        symbol: "iphone"
                    )
                }
                return
            }
            guard stream == PhoneSound.callVoiceStream else { return }
            CallWindow.shared.universalCall(device: from, on: false)
            if universalCallAudio.device == from { universalCallAudio.stop() }
            switch reason {
            case "shizuku":
                FloatingToast.show(String(localized: "Universal Call needs Shizuku on the phone, with Tandem allowed in it."), symbol: "exclamationmark.triangle.fill")
            case "audio":
                FloatingToast.show(String(localized: "This phone does not let Tandem read the call."), symbol: "exclamationmark.triangle.fill")
            default:
                break
            }
        case let .callAudioData(from, stream, seq, data):
            PhoneSound.shared.sink.onAudio(from: from, stream: stream, seq: seq, pcm: data)
        }
    }

    /// Text that a device sent goes into the clipboard history with that device as its source.
    private func recordIncoming(_ text: String, from id: String) {
        guard let source = device(id) else { return }
        ClipboardHistory.shared.record(text: text, app: nil, appName: nil, device: source.name, devicePlatform: source.platform.symbol)
    }

    // MARK: Speaker

    /// Plays this Mac's sound on a phone. The tap is opened first to learn the format, the phone is told,
    /// and only then does sound flow, so the phone's speaker is ready when the first packet arrives.
    /// `forScreen`: for a device that looks at this Mac's screen, on the stream of a phone's sound, which every app plays.
    func startSpeaker(on id: String, forScreen: Bool = false) {
        guard let engine, device(id)?.online == true else {
            showToast(String(localized: "That device is not connected right now"))
            return
        }
        // A device never plays and sends with the same other device at once, so a stop from it always says which of the two it ends.
        if PhoneSound.shared.isPlaying(from: id) {
            if !forScreen { showToast(String(localized: "The sound of \(device(id)?.name ?? "?") plays here now. Stop that first, or the sound would go back and forth.")) }
            return
        }
        stopSpeaker(tellPhone: true, state: .off)
        // A computer plays only the stream a device's own sound uses. A phone takes any, and a new number each time keeps late
        // packets of the last start out; it skips that one, which is what the phone itself sends on.
        if forScreen || device(id)?.platform != .android {
            speakerStream = PhoneSound.stream
        } else {
            repeat { speakerStream &+= 1 } while speakerStream == PhoneSound.stream || speakerStream == PhoneMicrophone.stream
        }
        let stream = speakerStream
        speaker = .starting(id)
        // Chosen as an output, it stops again when another is chosen.
        speakerViaOutput = speakerDevices.selectedPhone == id
        let mute = UserDefaults.standard.object(forKey: "audioMuteLocal") as? Bool ?? true
        let tap = SpeakerCapture.make()
        self.tap = tap
        Task { @MainActor [weak self] in
            do {
                let format = try tap.prepare(muteLocal: mute)
                try await engine.sendAudioStart(target: id, stream: stream, sampleRate: format.sampleRate, channels: format.channels)
                let limit = Int(engine.audioPayloadLimit(id: id))
                let frameBytes = Int(format.channels) * 2
                // A datagram has room for a few milliseconds of sound; less than this means there is no connection.
                guard limit >= 400 else { throw SystemAudioTap.Failure.step("connection", -1) }
                try tap.start(handler: Self.sender(engine: engine, id: id, stream: stream, chunk: limit / frameBytes * frameBytes))
                guard let self, self.tap === tap else { tap.stop(); return }
                self.speaker = .on(id)
                self.speakerStartedAt = Date()
                self.watchSpeaker(tap: tap, id: id, stream: stream, mute: mute)
            } catch {
                guard let self, self.tap === tap else { tap.stop(); return }
                self.stopSpeaker(tellPhone: true, state: .failed(error.localizedDescription))
                self.speakerDevices.leaveTandemSpeaker()
                // A phone says it on the row of its page; a computer has no such row.
                if self.device(id)?.platform != .android { self.showToast(error.localizedDescription) }
            }
        }
    }

    /// Cuts what the capture delivers into packets and sends them, in order, without ever waiting.
    private nonisolated static func sender(engine: TandemEngine, id: String, stream: UInt8, chunk: Int) -> @Sendable (Data) -> Void {
        final class Pending: @unchecked Sendable {
            var bytes = Data()
            var seq: UInt32 = 0
        }
        let pending = Pending()
        OutputVolume.shared.start()
        return { pcm in
            // The volume keys of this Mac turn the other device up and down.
            var pcm = pcm
            OutputVolume.apply(OutputVolume.shared.gain, to: &pcm)
            pending.bytes.append(pcm)
            while pending.bytes.count >= chunk {
                let packet = Data(pending.bytes.prefix(chunk))
                pending.bytes.removeFirst(chunk)
                try? engine.sendAudio(target: id, stream: stream, seq: pending.seq, pcm: packet)
                pending.seq &+= 1
            }
        }
    }

    /// Notices a capture that has gone quiet because the output it was clocked by went away (headphones
    /// unplugged, say) and opens it again on the new default output.
    private func watchSpeaker(tap: any SoundCapture, id: String, stream: UInt8, mute: Bool) {
        speakerWatch?.cancel()
        speakerWatch = Task { @MainActor [weak self] in
            var current = tap
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(2))
                guard let self, case .on = self.speaker, self.tap === current, let engine = self.engine else { return }
                guard Date().timeIntervalSince(current.lastDelivery) > 4 else { continue }
                current.stop()
                let fresh = SpeakerCapture.make()
                do {
                    let format = try fresh.prepare(muteLocal: mute)
                    let frameBytes = Int(format.channels) * 2
                    let limit = Int(engine.audioPayloadLimit(id: id))
                    try fresh.start(handler: Self.sender(engine: engine, id: id, stream: stream, chunk: limit / frameBytes * frameBytes))
                    self.tap = fresh
                    current = fresh
                } catch {
                    self.stopSpeaker(tellPhone: true, state: .failed(error.localizedDescription))
                self.speakerDevices.leaveTandemSpeaker()
                    return
                }
            }
        }
    }

    func stopSpeaker(tellPhone: Bool, state: SpeakerState = .off) {
        speakerWatch?.cancel()
        speakerWatch = nil
        tap?.stop()
        tap = nil
        if tellPhone, let id = speaker.device, let engine {
            let stream = speakerStream
            Task { try? await engine.sendAudioStop(target: id, stream: stream) }
        }
        speaker = state
        speakerViaOutput = false
    }

    /// Starts or stops the sound on a phone, the way choosing or leaving its output in the sound menu does.
    func toggleSpeaker(for id: String) {
        if speaker.device == id {
            stopSpeaker(tellPhone: true)
            // Leaving its output chosen would play on this Mac's speakers under another name.
            if speakerDevices.selectedPhone == id { speakerDevices.restoreOutput() }
        } else if speakerEnabled(for: id), speakerDevices.created[id] != nil, speakerDevices.selectedPhone != id, speakerDevices.select(phone: id) {
            // Chosen like a person would: the sound menu shows what is going on, and the watcher starts the sound.
        } else {
            startSpeaker(on: id)
        }
    }

    // MARK: Phones as sound outputs

    func speakerEnabled(for id: String) -> Bool { !speakerOff.contains(id) }

    /// Offers a phone as a sound output, or stops offering it. On by default; it only makes the phone a choice.
    func setSpeakerEnabled(_ on: Bool, for id: String) {
        if on { speakerOff.remove(id) } else { speakerOff.insert(id) }
        UserDefaults.standard.set(Array(speakerOff), forKey: "speakerOffPhones")
        if !on {
            if speaker.device == id { stopSpeaker(tellPhone: true) }
            if speakerDevices.selectedPhone == id { speakerDevices.restoreOutput() }
        }
        reconcileSpeakerDevices()
    }

    private func reconcileSpeakerDevices() {
        speakerDevices.sync(
            // Not offered while it is inactive: the sound would go nowhere.
            phones: devices.filter { $0.platform == .android && speakerEnabled(for: $0.id) && !InactiveLinks.shared.cutOff($0.id) }.map { (id: $0.id, name: $0.name) },
            enabled: true
        )
    }

    /// A phone's output was chosen in System Settings or the sound menu, or something else was after one had been.
    private func outputChosen(phone: String?, uid: String?) {
        if let phone {
            guard device(phone)?.online == true else {
                showToast(String(localized: "Your phone is not connected, so the sound stays on this Mac"))
                return
            }
            startSpeaker(on: phone)
        } else if speakerViaOutput {
            stopSpeaker(tellPhone: true)
        }
    }

    // MARK: Music

    private func startMedia() {
        macMedia.onChange = { [weak self] in
            self?.publishMedia()
            // What this Mac plays decides which of the phone's players are worth showing.
            self?.refreshNowPlaying()
        }
        nowPlaying.onCommand = { [weak self] action, position in self?.nowPlayingCommand(action, position) }
        if mediaShare { macMedia.start() }
    }

    /// Tells the phones what this Mac plays: the whole list, so a player that is gone drops off.
    func publishMedia(only: [String]? = nil) {
        guard let engine else { return }
        let phones = only ?? devices.filter { $0.platform == .android }.map(\.id)
        guard !phones.isEmpty else { return }
        let players = mediaShare ? macMedia.players : []
        Task { _ = try? await engine.sendMediaPlayers(targets: phones, players: players) }
        // A cover goes to each phone once, and again to a phone that has just connected and knows nothing.
        for player in players where player.art != 0 {
            guard let jpeg = macMedia.cover(for: player.art) else { continue }
            let fresh = phones.filter { coversSent[$0, default: []].insert(player.art).inserted }
            if !fresh.isEmpty { Task { _ = try? await engine.sendMediaArt(targets: fresh, key: player.art, jpeg: jpeg) } }
        }
    }

    private func mediaSettingChanged() {
        if mediaShare {
            macMedia.start()
            publishMedia()
        } else {
            macMedia.stop()
            remoteMedia = [:]
            publishMedia()
        }
        refreshNowPlaying()
    }

    /// Says to the system what the phone plays, or that nothing does. Cheap to call: it only publishes a change.
    func refreshNowPlaying() {
        guard mediaShare, systemNowPlaying, let (device, player) = activePhonePlayer else {
            nowPlaying.update(nil, cover: nil)
            return
        }
        var elapsed: Double?
        if let position = player.positionMs {
            let reported = remoteMedia[device.id]?.at ?? Date()
            elapsed = Double(position) / 1000 + (player.playing ? max(0, Date().timeIntervalSince(reported)) : 0)
        }
        let cover = player.art == 0 ? nil : mediaArt[player.art]
        nowPlaying.update(SystemNowPlaying.Item(deviceID: device.id, player: player, elapsed: elapsed), cover: cover)
    }

    private func nowPlayingCommand(_ action: TandemMediaAction, _ positionMs: UInt64?) {
        guard let (device, player) = activePhonePlayer else { return }
        sendMedia(action, player: player, to: device.id, positionMs: positionMs)
    }

    /// The colour of a picture as a whole: drawn down to one pixel, which averages it.
    nonisolated static func averageColor(of image: NSImage) -> NSColor? {
        guard let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
        var pixel = [UInt8](repeating: 0, count: 4)
        let drawn = pixel.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(
                data: buffer.baseAddress, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
            ) else { return false }
            context.interpolationQuality = .high
            context.draw(cg, in: CGRect(x: 0, y: 0, width: 1, height: 1))
            return true
        }
        guard drawn else { return nil }
        return NSColor(srgbRed: CGFloat(pixel[0]) / 255, green: CGFloat(pixel[1]) / 255, blue: CGFloat(pixel[2]) / 255, alpha: 1)
    }

    /// What a phone plays that is worth showing: not what this Mac already plays, such as a phone
    /// that only remote controls this Mac's Spotify.
    func visibleMedia(for deviceID: String) -> [TandemMediaPlayer] {
        guard mediaShare, let remote = remoteMedia[deviceID] else { return [] }
        return tandemMediaVisible(local: macMedia.players, remote: remote.players)
    }

    func sendMedia(_ action: TandemMediaAction, player: TandemMediaPlayer, to deviceID: String, positionMs: UInt64? = nil) {
        guard let engine else { return }
        Task { try? await engine.sendMediaCommand(target: deviceID, player: player.id, action: action, positionMs: positionMs) }
    }

    // MARK: Transfers

    private func transferID(offer: UInt64, index: UInt32, incoming: Bool) -> String {
        "\(offer)-\(index)-\(incoming ? "in" : "out")"
    }

    private func updateTransfer(offer: UInt64, index: UInt32, peer: String, incoming: Bool, name: String, done: UInt64, total: UInt64) {
        let id = transferID(offer: offer, index: index, incoming: incoming)
        let now = Date()
        if let position = transfers.firstIndex(where: { $0.id == id }) {
            var item = transfers[position]
            // The last word of progress can come just after the end: it must not make a finished file look busy again forever.
            guard item.state == .active else { return }
            let elapsed = now.timeIntervalSince(item.updated)
            if elapsed > 0.05, done >= item.done {
                let instant = Double(done - item.done) / elapsed
                item.speed = item.speed == 0 ? instant : item.speed * 0.7 + instant * 0.3
            }
            item.done = done
            item.total = total
            item.updated = now
            item.state = .active
            transfers[position] = item
        } else {
            transfers.insert(
                TransferItem(id: id, peer: peer, name: name, done: done, total: total, incoming: incoming, state: .active, started: now, updated: now),
                at: 0
            )
        }
    }

    private func finishTransfer(offer: UInt64, index: UInt32, peer: String, incoming: Bool, name: String, size: UInt64, location: String?, error: String?) {
        let id = transferID(offer: offer, index: index, incoming: incoming)
        let now = Date()
        var item = transfers.first { $0.id == id } ?? TransferItem(
            id: id, peer: peer, name: name, done: size, total: size, incoming: incoming, state: .done, started: now, updated: now
        )
        item.state = error == nil ? .done : .failed
        item.error = error
        item.location = location
        item.done = error == nil ? max(item.total, size) : item.done
        item.total = max(item.total, size)
        item.speed = 0
        item.updated = now
        if let position = transfers.firstIndex(where: { $0.id == id }) {
            transfers[position] = item
        } else {
            transfers.insert(item, at: 0)
        }
        if transfers.count > 60 { transfers.removeLast(transfers.count - 60) }
        if !incoming { OutgoingFiles.remove(outgoing.finished(offer: offer, index: index, peer: peer, ok: error == nil)) }

        if incoming, error == nil, let location, !InsertFromPhone.shared.owns(offer: offer) {
            let from = device(peer)?.name ?? "?"
            Notifier.shared.postFileReceived(name: name, from: from, location: location)
            if ReceivedImages.copy(URL(fileURLWithPath: location)) {
                showToast(ReceivedImages.pasteEnabled ? String(localized: "Picture copied and pasted") : String(localized: "Picture copied to the clipboard"))
            }
        }
    }

    func clearFinishedTransfers() {
        transfers.removeAll { $0.state != .active }
    }

    // MARK: Acting on a transfer

    /// Where the file of a transfer lives: where it was stored, or for a sent file
    /// where it was sent from.
    func filePath(_ item: TransferItem) -> String? {
        item.location ?? (item.incoming ? nil : outgoing.source(transfer: item.id))
    }

    /// Whether the file behind a transfer can be found on disk right now.
    func canOpen(_ item: TransferItem) -> Bool {
        guard item.state == .done, let path = filePath(item) else { return false }
        return FileManager.default.fileExists(atPath: path)
    }

    func open(_ item: TransferItem) {
        guard canOpen(item), let path = filePath(item) else {
            if item.state == .done { showToast(String(localized: "The file is no longer there")) }
            return
        }
        NSWorkspace.shared.open(URL(fileURLWithPath: path))
    }

    func reveal(_ item: TransferItem) {
        guard canOpen(item), let path = filePath(item) else { return }
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
    }

    func copyPath(_ item: TransferItem) {
        guard let path = filePath(item) else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(path, forType: .string)
        showToast(String(localized: "Path copied"))
    }

    /// Stops a transfer that is running, here and on the other device. The files that were done stay.
    func cancelTransfer(_ item: TransferItem) {
        guard let engine, item.state == .active, let offer = UInt64(item.id.split(separator: "-").first ?? "") else { return }
        Task { try? await engine.cancelTransfer(peer: item.peer, offer: offer, incoming: item.incoming) }
    }

    /// Takes transfers off the list. A transfer that is still running stays.
    func removeFromList(_ ids: Set<String>) {
        transfers.removeAll { ids.contains($0.id) && $0.state != .active }
    }

    /// Asks for a yes before a received file is trashed. Only files that arrived here
    /// qualify: a sent file is the person's own original.
    func requestTrash(_ item: TransferItem) {
        guard item.incoming, canOpen(item) else { return }
        pendingTrash = item
    }

    func confirmTrash(_ item: TransferItem) {
        pendingTrash = nil
        guard item.incoming, let path = item.location else { return }
        do {
            try FileManager.default.trashItem(at: URL(fileURLWithPath: path), resultingItemURL: nil)
            removeFromList([item.id])
            showToast(String(localized: "Moved to the Trash"))
        } catch {
            showToast(String(localized: "Could not move the file to the Trash"))
        }
    }

    // MARK: Sending

    /// The task ends once the offer is out (or failed), for a drag that must not end before that.
    @discardableResult
    func send(urls: [URL], to ids: [String], origin: TandemShareOrigin = .files) -> Task<Bool, Never>? {
        guard let engine, !urls.isEmpty, !ids.isEmpty else { return nil }
        return Task {
            var temporary: [URL] = []
            do {
                var files: [TandemOutgoingFile] = []
                for url in urls {
                    // Zipping a folder takes a while: not on the main thread, where it froze the window.
                    let prepared = try await Task.detached(priority: .userInitiated) { try FileKind.prepareForSending(url) }.value
                    if prepared != url { temporary.append(prepared.deletingLastPathComponent()) }
                    let size = (try? prepared.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
                    files.append(TandemOutgoingFile(
                        source: prepared.path,
                        name: prepared.lastPathComponent,
                        size: UInt64(size),
                        mime: FileKind.mimeType(for: prepared)
                    ))
                }
                // Asked before it goes, so nobody waits for files that the other side refuses for space (P5). Not in the middle of a drag
                // or a copy: the other side refuses those by itself if they do not fit.
                let short = (try? engine.shortOfSpace(targets: ids, files: files)) ?? []
                if case .files = origin, !short.isEmpty {
                    let names = short.compactMap { device($0)?.name }.joined(separator: ", ")
                    GlassQuestion.shared.ask(
                        symbol: "externaldrive.badge.exclamationmark",
                        title: String(localized: "Not enough space on \(names)"),
                        body: String(localized: "It has less free space than these files take. If they do not fit, it refuses them."),
                        answers: [
                            GlassQuestion.Answer(title: "Cancel") { OutgoingFiles.remove(temporary) },
                            GlassQuestion.Answer(title: "Send anyway", prominent: true) { [weak self] in
                                Task { await self?.sendPrepared(engine: engine, files: files, sources: urls.map(\.path), temporary: temporary, to: ids, origin: origin) }
                            },
                        ]
                    )
                    return false
                }
                return await sendPrepared(engine: engine, files: files, sources: urls.map(\.path), temporary: temporary, to: ids, origin: origin)
            } catch {
                OutgoingFiles.remove(temporary)
                showToast(error.localizedDescription)
                return false
            }
        }
    }

    /// Whether the offer went out, to someone now or to the queue.
    @discardableResult
    private func sendPrepared(engine: TandemEngine, files: [TandemOutgoingFile], sources: [String], temporary: [URL], to ids: [String], origin: TandemShareOrigin) async -> Bool {
        do {
            let report = try await engine.sendFiles(targets: ids, files: files, origin: origin)
            // A device in the queue (P3) still needs the zips of folders, so they stay until it has them too.
            let waiting = report.sentTo + report.queued
            if waiting.isEmpty { OutgoingFiles.remove(temporary) } else {
                outgoing.sent(offer: report.offer, sources: sources, temporary: temporary, to: waiting)
            }
            UnderwayTransfers.shared.refresh()
            if !report.queued.isEmpty {
                // It waits in the queue (P3): no warning that it failed, only where it is.
                let names = report.queued.compactMap { device($0)?.name }.joined(separator: ", ")
                showToast(String(localized: "Waits for \(names). It goes as soon as it is back."))
            } else if report.sentTo.isEmpty {
                showToast(String(localized: "That device is not connected right now"))
            } else if !report.offline.isEmpty {
                showToast(String(localized: "\(report.offline.count) device(s) were offline and did not get it"))
            }
            return !waiting.isEmpty
        } catch {
            OutgoingFiles.remove(temporary)
            showToast(error.localizedDescription)
            return false
        }
    }

    func sendClipboard(to ids: [String]) {
        guard let engine, let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else {
            showToast(String(localized: "There is no text on the clipboard"))
            return
        }
        Task {
            let reached = (try? await engine.sendClipboard(targets: ids, text: text, isUrl: ClipboardMonitor.looksLikeURL(text))) ?? []
            showToast(reached.isEmpty ? String(localized: "Not connected") : String(localized: "Clipboard sent"))
        }
    }

    /// Something from another device was put on the pasteboard: the watcher should not send it back.
    func clipboardWritten() {
        clipboard?.written()
    }

    private func localClipboardChanged(_ text: String, isURL: Bool) {
        guard let engine else { return }
        Task { await engine.clipboardChanged(text: text, isUrl: isURL) }
    }

    /// Phones that are ringing because of this Mac, so the button can turn into Stop. The
    /// phone does not report back, so it also lets go of the state after a minute.
    var ringing: Set<String> = []

    func ring(_ id: String, on: Bool) {
        if on {
            ringing.insert(id)
            Task {
                try? await Task.sleep(for: .seconds(60))
                ringing.remove(id)
            }
        } else {
            ringing.remove(id)
        }
        Task { try? await engine?.ring(target: id, on: on) }
    }

    /// The watch says itself whether it rings: the phone passes that on in its status.
    func ringWatch(_ id: String, on: Bool) {
        Task { try? await engine?.ringWatch(target: id, on: on) }
    }

    /// Asks the phone `id` for the heart rate of its watch now, or no longer. Again every half minute while it is shown.
    func watchHeartLive(_ id: String, on: Bool) {
        if !on { watchHeartNow[id] = nil }
        Task { try? await engine?.watchHeartLive(target: id, on: on) }
    }

    /// The phone keeps the name and tells everyone; empty is the plain name again.
    func renameWatch(_ id: String, name: String) {
        Task { try? await engine?.renameWatch(target: id, name: name) }
    }

    func startWatchMouse(_ id: String, table: Bool = false) {
        Task { try? await engine?.startWatchMouse(target: id, table: table) }
    }

    /// The watch closes its mouse screen. Its phone only does this for the computer the watch steers.
    func stopWatchMouse(_ id: String) {
        Task { try? await engine?.stopWatchMouse(target: id) }
    }

    func unpairWatch(_ id: String) {
        Task { try? await engine?.unpairWatch(target: id) }
    }

    /// Shown at once, so a switch does not jump back while the phone takes it in; its status says what came of it a moment later.
    func setWatchSettings(_ id: String, _ change: TandemWatchSettingsChange) {
        if let i = devices.firstIndex(where: { $0.id == id }), var settings = devices[i].status.watch?.settings {
            if let on = change.mouse { settings.mouse = on }
            if let on = change.sleepQuiet { settings.sleepQuiet = on }
            if let on = change.smartWake { settings.smartWake = on }
            if let on = change.heartAllDay { settings.heartAllDay = on }
            if let goal = change.stepGoal { settings.stepGoal = goal }
            devices[i].status.watch?.settings = settings
        }
        Task { try? await engine?.setWatchSettings(target: id, change: change) }
    }

    // MARK: Devices

    func remove(_ id: String) {
        Task {
            try? await engine?.removeDevice(id: id)
            HotspotProfiles.shared.forget(id)
            if hotspotNotice?.phone == id { hotspot.dismissNotice() }
            refreshDevices()
        }
    }

    /// Whether a device can be named from this Mac: one new enough to take a name for the whole circle (R-I33).
    func canRename(_ id: String) -> Bool { engine?.canRename(id: id) ?? false }

    /// Gives a device a name for every device of the circle, this Mac included.
    func renameDevice(_ id: String, to name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        if let i = devices.firstIndex(where: { $0.id == id }) { devices[i].name = trimmed }
        Task {
            try? await engine?.renameDevice(id: id, name: trimmed)
            refreshDevices()
        }
    }

    /// What a device may not do on this Mac (P6). Everything else it may.
    func deniedPermissions(_ id: String) -> [TandemPermission] { (try? engine?.deniedPermissions(id: id)) ?? [] }

    func setPermission(_ permission: TandemPermission, allowed: Bool, for id: String) {
        try? engine?.setPermission(id: id, permission: permission, allowed: allowed)
    }

    /// Shows a name in the sidebar while it is still being typed, without telling the
    /// engine or saving anything yet.
    func previewName(_ name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty { myName = trimmed }
    }

    /// Saves the name and sends it on. Kept in UserDefaults because the engine would
    /// otherwise start again from the Mac's own name on every launch.
    func rename(to name: String) {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        UserDefaults.standard.set(trimmed, forKey: Self.nameKey)
        myName = trimmed
        Task { try? await engine?.renameSelf(name: trimmed) }
    }

    func setSettings(_ device: TandemDevice, clipboard: Bool? = nil, autoAccept: Bool? = nil, notifications: Bool? = nil) {
        try? engine?.setDeviceSettings(
            id: device.id,
            clipboard: clipboard ?? device.clipboardEnabled,
            autoAccept: autoAccept ?? device.autoAccept,
            notifications: notifications ?? device.notificationsEnabled
        )
        refreshDevices()
    }

    // MARK: Pairing

    func beginPairing() {
        guard let engine else { return }
        pairing = PairingState(busy: false)
        do {
            let offer = try engine.createPairingOffer()
            pairing.uri = offer.uri
            pairing.code = offer.code
            DebugSupport.write(offer.uri, named: "pairing-uri.txt")
            pairing.expiresAt = Date(timeIntervalSince1970: Double(offer.expiresAtMs) / 1000)
        } catch {
            pairing.error = error.localizedDescription
        }
    }

    func endPairing() {
        engine?.cancelPairingOffer()
        pairing = PairingState()
    }

    func pair(uri: String) {
        guard let engine else { return }
        pairing.busy = true
        pairing.error = nil
        Task {
            do {
                let id = try await engine.pairWithUri(uri: uri)
                refreshDevices()
                pairing.busy = false
                pairing.joinedName = device(id)?.name ?? String(localized: "New device")
            } catch {
                pairing.busy = false
                pairing.error = Self.pairingMessage(for: error)
            }
        }
    }

    /// The core reports why a join failed in plain but technical words. The three
    /// that a person can act on get a friendly message, the rest is shown as it is.
    nonisolated static func pairingMessage(for error: Error) -> String {
        let raw: String
        switch error as? TandemError {
        case let .Pairing(reason)?, let .Failed(reason)?: raw = reason
        default: raw = error.localizedDescription
        }
        let text = raw.lowercased()
        if text.contains("the pairing code has expired") {
            return String(localized: "This code has expired. Ask the other device to show a new QR code.")
        }
        if text.contains("the pairing code did not match") {
            return String(localized: "This code does not match. Ask the other device to show a new QR code and scan that one.")
        }
        if text.contains("this device is not showing a pairing code") {
            return String(localized: "The other device is not showing a pairing code. Choose Pair a device on it and try again.")
        }
        if text.contains("accepted these digits") {
            return String(localized: "No device accepted that code. Check the 8 digits, or ask the other device to show a new one.")
        }
        if text.contains("no device is showing a code") {
            return String(localized: "No device is showing a code. Choose Pair a device on the other one, and check that both are on the same Wi-Fi.")
        }
        if text.contains("has 8 digits") {
            return String(localized: "A code has 8 digits. Type them, or paste the link.")
        }
        if text.contains("in a circle already") || text.contains("already in a circle") {
            return String(localized: "Both devices are in a circle. A device in a circle can only take in one that is not. Remove one of them from its circle first.")
        }
        if text.contains("has to be updated") || text.contains("needs an update") {
            return String(localized: "The other device needs the latest Tandem first.")
        }
        if text.contains("too many tries") {
            return String(localized: "Too many tries. Ask the other device to show a new code.")
        }
        return raw
    }

    func handle(url: URL) {
        guard url.scheme == "tandem" else { return }
        // The Share menu hands over the files it was given (see macos/ShareExtension).
        if url.host == "control" {
            ControlBridge.shared.perform(url)
            return
        }
        if url.host == "send" {
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            let urls = items.filter { $0.name == "file" }.compactMap(\.value).map { URL(fileURLWithPath: $0) }
                .filter { FileManager.default.fileExists(atPath: $0.path) }
            guard !urls.isEmpty else { return }
            // Chosen in the Share sheet: only that sheet knows the key. Anything else is asked, also with one device.
            let targets = items.filter { $0.name == "to" }.compactMap(\.value)
            let key = items.first { $0.name == "key" }?.value
            if !targets.isEmpty, ShareTargets.shared.trusts(key) {
                send(urls: urls, to: targets)
            } else {
                DevicePicker.send(urls)
            }
            return
        }
        // Any page or app can open such a link, and the device behind it would get this Mac's clipboard and files. So it asks first.
        let alert = NSAlert()
        alert.messageText = String(localized: "Pair with this device?")
        alert.informativeText = String(localized: "A link asks to pair. That device will get your clipboard, notifications and files. Only go on if you started this yourself.")
        alert.addButton(withTitle: String(localized: "Pair"))
        alert.addButton(withTitle: String(localized: "Cancel"))
        NSApp.activate(ignoringOtherApps: true)
        if alert.runModal() == .alertFirstButtonReturn { pair(uri: url.absoluteString) }
    }

    // MARK: Status

    /// Opens the folder with the days of the traffic log (one file per day, JSON lines) in Finder.
    func openTrafficLog() {
        guard let engine else { return }
        let url = URL(fileURLWithPath: engine.trafficDir())
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        NSWorkspace.shared.open(url)
    }

    func pushStatus() {
        guard let engine else { return }
        // The battery of this Mac is read here, so the widget hears of it here.
        BatteryBridge.shared.publish()
        var status = TandemStatus(battery: nil, network: nil, hotspot: nil, dnd: nil, locked: nil, freeStorage: nil, asleep: false, wakeMac: WiredAddress.mac(), muted: OutputMute.isMuted(), awake: KeepAwake.shared.on)
        status.lock = ScreenLock.canLock
        status.locked = ScreenLock.isLocked
        status.btAddress = BluetoothAddress.mine()
        status.battery = PowerReader.battery()
        status.network = TandemNetwork(
            kind: network.isOnline ? .wifi : .none,
            ssid: nil,
            metered: network.usesCellularHotspot,
            roaming: false,
            signal: nil
        )
        Task {
            var status = status
            let free = await Task.detached { DownloadFolder.freeSpace() }.value
            status.freeStorage = free == DownloadFolder.unknownFreeSpace ? free : Self.roundedStorage(Int64(clamping: free))
            status.network?.ssid = await WiFiName.current()
            await engine.updateStatus(status: status)
        }
    }

    /// Exact free bytes change with every file that is written, and each change would be a status sent for nothing. A person sees whole
    /// gigabytes, or hundreds of megabytes when it gets tight. The same steps as on Android.
    nonisolated static func roundedStorage(_ bytes: Int64) -> UInt64 {
        let step: Int64 = bytes < 5_000_000_000 ? 100_000_000 : 1_000_000_000
        return UInt64(max(0, bytes / step * step))
    }

    /// Forgets the identity and every pairing, then starts fresh.
    func resetEverything() {
        Task {
            await stop()
            await TandemSpotlight.forgetEverything()
            try? FileManager.default.removeItem(at: Self.supportDirectory())
            relaunch()
        }
    }

    func relaunch() {
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.createsNewApplicationInstance = true
        NSWorkspace.shared.openApplication(at: Bundle.main.bundleURL, configuration: configuration) { _, _ in
            DispatchQueue.main.async { NSApp.terminate(nil) }
        }
    }

    // MARK: Helpers for other components

    var engineHandle: TandemEngine? { engine }

    /// Says "asleep" just before the Mac goes to sleep, so the phone can show that and try to wake it,
    /// and "awake" when it is back. Without the first, a sleeping Mac looks the same as one that is off.
    @ObservationIgnored private let sleepGate = SleepGate()

    private func observeSleep() {
        let center = NSWorkspace.shared.notificationCenter
        sleepGate.beforeSleep = { [weak self] done in
            MainActor.assumeIsolated {
                self?.stopSpeaker(tellPhone: true)
                guard let engine = self?.engine else { return done() }
                let status = TandemStatus(battery: nil, network: nil, hotspot: nil, dnd: nil, locked: nil, freeStorage: nil, asleep: true, wakeMac: WiredAddress.mac(), muted: nil)
                Task {
                    await engine.updateStatus(status: status)
                    // The status goes out on its own; a moment for it to leave before the network does.
                    try? await Task.sleep(for: .milliseconds(800))
                    done()
                }
            }
        }
        sleepGate.start()
        center.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.pushStatus() }
        }
    }

    /// Looks for the phones over Bluetooth while they are out of reach over the network: to see that each is in range (and
    /// say so), and to open a link for clipboard and notifications when the two share a key. Two looks in a row must
    /// agree first, because a phone that just dropped off Wi-Fi usually comes straight back.
    private func startBleWatch() {
        let onNearby: @Sendable (String, Bool) -> Void = { [weak self] id, near in
            Task { @MainActor in
                guard let self else { return }
                if near { self.bleNearby.insert(id) } else { self.bleNearby.remove(id) }
            }
        }
        bleWatch?.cancel()
        bleWatch = Task { @MainActor [weak self] in
            var lastPhones: Set<String> = []
            var lastComputers: Set<String> = []
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(3), tolerance: .seconds(1))
                guard let self, let engine = self.engine else { continue }
                let messages = UserDefaults.standard.object(forKey: "bleMessages") as? Bool ?? true
                // The beacon is also what the hotspot is asked for, so it is looked for when that is switched on.
                let looking = messages || self.hotspot.autoEnabled
                // Every phone that is away, not only the first in the list: with two phones away the second was never seen.
                // An inactive one shows as away too, and is left alone: nothing may go to it, over the air neither.
                let offline = looking ? Set(self.devices.filter { $0.platform == .android && !$0.online && !InactiveLinks.shared.cutOff($0.id) }.map(\.id)) : []
                let phones = offline.intersection(lastPhones)
                for id in phones {
                    let messenger = self.blePhones[id] ?? BleMessenger()
                    messenger.onNearby = onNearby
                    self.blePhones[id] = messenger
                    // A beacon that shows no tag could be any of them, so it is only tried when one phone is looked for.
                    messenger.want(phoneId: id, canLink: messages && engine.bleReady(id: id), mayGuess: phones.count == 1, engine: engine)
                }
                for (id, messenger) in self.blePhones where !phones.contains(id) {
                    messenger.want(phoneId: nil, canLink: false, engine: engine)
                    self.blePhones[id] = nil
                    self.bleNearby.remove(id)
                }
                // Other computers that are out of reach on the network and say they take messages over Bluetooth. The one with the lower
                // id looks for the other (it also made the key), so a pair has one link and not two.
                let away = looking ? Set(self.devices.filter { $0.platform != .android && $0.caps.contains("ble.link") && !$0.online && !InactiveLinks.shared.cutOff($0.id) }.map(\.id)) : []
                let steady = away.intersection(lastComputers)
                let toFind = steady.filter { engine.bleIsCentralFor(id: $0) }
                for id in toFind {
                    let messenger = self.bleComputers[id] ?? BleMessenger()
                    messenger.onNearby = onNearby
                    self.bleComputers[id] = messenger
                    messenger.want(phoneId: id, canLink: messages && engine.bleReady(id: id), engine: engine)
                }
                for (id, messenger) in self.bleComputers where !toFind.contains(id) {
                    messenger.want(phoneId: nil, canLink: false, engine: engine)
                    self.bleComputers[id] = nil
                    self.bleNearby.remove(id)
                }
                // Waiting for the ones that look for this Mac, as long as one of them is out of reach.
                self.bleHub.setEnabled(messages && steady.contains { !engine.bleIsCentralFor(id: $0) }, engine: engine)
                lastComputers = away
                lastPhones = offline
            }
        }
    }

    private func remember(_ notification: TandemNotification, from device: String, deviceName: String, code: String?) {
        // Ongoing ones (music, navigation, downloads) come and go; they do not belong on a list.
        guard !notification.ongoing else { return }
        let item = MirroredNotification(
            device: device, deviceName: deviceName, key: notification.key,
            appId: notification.appId, appName: notification.appName, title: notification.title, text: notification.text,
            date: notification.ts > 0 ? Date(timeIntervalSince1970: TimeInterval(notification.ts) / 1000) : Date(),
            code: code
        )
        mirrored.removeAll { $0.device == device && $0.key == notification.key }
        mirrored.insert(item, at: 0)
        if mirrored.count > 200 { mirrored.removeLast(mirrored.count - 200) }
    }

    func clearMirrored() { mirrored.removeAll() }

    func setIcon(_ symbol: String?, for id: String) {
        if let symbol { deviceIcons[id] = symbol } else { deviceIcons.removeValue(forKey: id) }
        UserDefaults.standard.set(deviceIcons, forKey: "deviceIcons")
    }

    /// Asks a device to open the page of its settings where a feature it is missing is turned on, and says where to look.
    /// Asks the connected devices for their settings and waits for them, four seconds at most: one older than this never answers.
    /// Returns what came, and the names of the devices that are not in it.
    func collectBackup() async -> (parts: [String], missing: [String]) {
        let offline = devices.filter { !$0.online }.map(\.name)
        let online = devices.filter(\.online).map(\.id)
        guard let engine, !online.isEmpty else { return ([], offline) }
        let ask = UInt64.random(in: 1...UInt64.max)
        backupParts[ask] = [:]
        defer { backupParts[ask] = nil }
        let reached = Set((try? await engine.askBackup(targets: online, id: ask)) ?? [])
        for _ in 0..<40 {
            if (backupParts[ask]?.count ?? 0) >= reached.count { break }
            try? await Task.sleep(for: .milliseconds(100))
        }
        let parts = backupParts[ask] ?? [:]
        let silent = devices.filter { $0.online && parts[$0.id] == nil }.map(\.name)
        return (Array(parts.values), offline + silent)
    }

    func openSettings(on id: String, page: String) {
        guard let engine else { return }
        let name = device(id)?.name ?? String(localized: "that device")
        Task {
            do {
                try await engine.openSettingsOn(target: id, page: page)
                showToast(String(localized: "Look at \(name): the setting is open there"))
            } catch {
                showToast(String(localized: "\(name) cannot be reached right now"))
            }
        }
    }

    func showToast(_ text: String) {
        toast = text
        toastTask?.cancel()
        toastTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(3.2))
            if !Task.isCancelled { toast = nil }
        }
    }
}

/// Bridges the Rust event thread to the main actor in order.
final class EventForwarder: TandemEventSink, @unchecked Sendable {
    private let continuation: AsyncStream<TandemEvent>.Continuation

    init(continuation: AsyncStream<TandemEvent>.Continuation) {
        self.continuation = continuation
    }

    func onEvent(event: TandemEvent) {
        continuation.yield(event)
    }
}

extension Bundle {
    var appVersion: String {
        (infoDictionary?["CFBundleShortVersionString"] as? String) ?? "0.0.0"
    }
}

/// A notification a phone showed, kept for the Notifications page.
struct MirroredNotification: Identifiable, Equatable {
    var id: String { "\(device).\(key)" }
    let device: String
    let deviceName: String
    let key: String
    let appId: String
    let appName: String
    let title: String
    let text: String
    let date: Date
    /// The verification code in it, if there is one, for a button that copies it.
    var code: String? = nil
}

/// A heart rate the watch measured just now, with when this Mac heard it: one that stops coming is not the heart rate now any more.
struct HeartNow: Equatable {
    let bpm: Int
    let at: Date

    /// The watch sends it every two seconds.
    func fresh(at now: Date) -> Bool { now.timeIntervalSince(at) < 8 }
}
