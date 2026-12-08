import AVFoundation
import Foundation
import Synchronization
import TandemCore
import TandemLogic

/// Universal Call on this Mac: the other person's voice and this Mac's microphone, in one audio engine with the voice processing of
/// macOS on. Played and recorded apart, the microphone heard the speakers and the other person heard themselves back (2026-12-08);
/// macOS takes out the echo of what the same engine plays, as it does for FaceTime.
///
/// It opens once the phone says it reads the call (`callAudioStart` on the voice stream), so it never runs for a phone that cannot.
/// The phone turns its own microphone off and plays these samples into the call, 16 kHz mono 16 bit (see `UniversalCallConverter`).
/// The microphone permission is asked the first time; Info.plist carries the reason (NSMicrophoneUsageDescription).
///
/// Starting and stopping the engine happen on a queue of their own: with voice processing macOS builds a combined device first, which
/// took up to a second and made the buttons of the call card stall when it ran on the main thread.
@MainActor
final class UniversalCallAudio {
    private struct Running {
        let audio: AVAudioEngine
    }

    private var running: Running?
    private var ring: SoundRing?
    /// Looks at the ring once a second for the indicator of a weak connection on the call card.
    private var watch: Task<Void, Never>?
    /// Counts the starts: one that finishes after a newer start or a stop is thrown away.
    private var generation = 0
    private let setup = DispatchQueue(label: "nl.markmaaktmedia.tandem.universal-call", qos: .userInitiated)
    /// The phone that has the call here now (also while it starts).
    private(set) var device: String?
    /// What the phone sends its voice at, for a fallback that only plays.
    private(set) var sampleRate: UInt32 = 16_000
    /// The ringing tone while a call this phone makes is not answered yet: the phone makes it itself, so it is not in the call's sound.
    private let tone = RingbackTone()

    /// On while the other side has not answered a call this phone makes.
    var ringback: Bool {
        get { tone.isOn }
        set { tone.set(newValue) }
    }

    /// Plays [id]'s call and sends this Mac's microphone back. [started] runs once both run, [refused] when macOS gives no microphone.
    func start(
        id: String, sampleRate: UInt32, engine: TandemEngine,
        started: @escaping @MainActor () -> Void, refused: @escaping @MainActor () -> Void
    ) {
        guard device != id else { return }
        stop()
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: break
        case .notDetermined:
            device = id
            let mine = generation
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                Task { @MainActor [weak self] in
                    // The call may have moved back or ended while the question was open.
                    guard let self, self.generation == mine, self.device == id else { return }
                    self.device = nil
                    if granted {
                        self.start(id: id, sampleRate: sampleRate, engine: engine, started: started, refused: refused)
                    } else {
                        refused()
                    }
                }
            }
            return
        default:
            refused()
            return
        }

        generation += 1
        let mine = generation
        device = id
        self.sampleRate = sampleRate
        // The other person's voice: the same ring the other sound of a phone uses, filled from the network by `PhoneSound.sink`.
        // Media of the same phone that played here gives way: the network side keeps one ring per phone.
        let ring = SoundRing()
        // A conversation wants the shortest wait, whatever is chosen for music: a hiccup is better than talking over each other.
        let delay = SoundDelay.low
        ring.reset(channels: 1, sampleRate: Int(sampleRate), prebufferMs: delay.prebufferMs, maxMs: delay.maxMs, keepMs: delay.keepMs)
        PhoneSound.shared.stop(device: id)
        PhoneSound.shared.sink.set(ring, stream: PhoneSound.callVoiceStream, for: id)
        let tone = tone
        let limit = Int(engine.audioPayloadLimit(id: id)) / 2 * 2

        setup.async {
            let audio = Self.build(ring: ring, tone: tone, sampleRate: sampleRate, to: id, via: engine, limit: limit)
            Task { @MainActor [weak self] in
                guard let self, self.generation == mine, self.device == id, let audio else {
                    // Stopped while it started, or it could not start.
                    if let audio { self?.setup.async { Self.tearDown(audio) } }
                    if let self, self.generation == mine, self.device == id {
                        self.device = nil
                        PhoneSound.shared.sink.set(nil, stream: 0, for: id)
                        refused()
                    }
                    return
                }
                self.running = Running(audio: audio)
                self.ring = ring
                self.watchConnection(of: id)
                started()
            }
        }
    }

    /// Stops playing and recording; the phone takes the call back when it hears that it moved back.
    func stop() {
        generation += 1
        let id = device
        device = nil
        tone.set(false)
        if let running {
            let audio = running.audio
            setup.async { Self.tearDown(audio) }
        }
        running = nil
        watch?.cancel()
        watch = nil
        ring = nil
        if let id { CallWindow.shared.weakConnection(device: id, weak: false) }
        // A fallback that only plays has a ring of its own there by now.
        if let id, !PhoneSound.shared.isPlaying(from: id) { PhoneSound.shared.sink.set(nil, stream: 0, for: id) }
    }

    /// The voice from the phone, judged each second: no packets at all, more than one in twelve missing, or the sound running dry twice
    /// is a weak second. Two weak seconds in a row show it on the card, three good ones take it away, so one hiccup does not blink.
    /// Only this direction can be seen here; what the phone misses of this Mac it does not say.
    private func watchConnection(of id: String) {
        watch?.cancel()
        watch = Task { @MainActor [weak self] in
            var weakSeconds = 0
            var goodSeconds = 0
            var shown = false
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1))
                guard let self, let ring = self.ring, self.device == id else { return }
                // Not judged while the phone still dials: no voice comes before the other side answers.
                if self.ringback { continue }
                let stats = ring.takeStats()
                let total = stats.received + stats.missing
                let weak = stats.received == 0 || (total > 0 && Double(stats.missing) / Double(total) > 1.0 / 12) || stats.dry >= 2
                if weak {
                    weakSeconds += 1
                    goodSeconds = 0
                } else {
                    goodSeconds += 1
                    weakSeconds = 0
                }
                if !shown, weakSeconds >= 2 {
                    shown = true
                    CallWindow.shared.weakConnection(device: id, weak: true)
                } else if shown, goodSeconds >= 3 {
                    shown = false
                    CallWindow.shared.weakConnection(device: id, weak: false)
                }
            }
        }
    }

    /// The engine with voice processing, the voice of the call and the ringing tone, and the microphone sent to [id]. Nil when it does
    /// not start. Runs on the setup queue.
    private nonisolated static func build(
        ring: SoundRing, tone: RingbackTone, sampleRate: UInt32, to id: String, via engine: TandemEngine, limit: Int
    ) -> AVAudioEngine? {
        let audio = AVAudioEngine()
        let input = audio.inputNode
        // Before anything is connected: it changes the formats of both ends. Without it the call still works, with the echo.
        do {
            try input.setVoiceProcessingEnabled(true)
            // Other sound on the Mac stays as loud as it can during the call.
            input.voiceProcessingOtherAudioDuckingConfiguration = .init(enableAdvancedDucking: false, duckingLevel: .min)
        } catch {
            NSLog("[UniversalCall] no voice processing: %@", String(describing: error))
        }
        guard let playFormat = AVAudioFormat(standardFormatWithSampleRate: Double(sampleRate), channels: 1) else { return nil }
        let voice = AVAudioSourceNode(format: playFormat) { _, _, frames, list -> OSStatus in
            ring.fill(list: list, frames: Int(frames))
            return noErr
        }
        audio.attach(voice)
        audio.connect(voice, to: audio.mainMixerNode, format: playFormat)
        let ringing = AVAudioSourceNode(format: playFormat) { _, _, frames, list -> OSStatus in
            tone.fill(list: list, frames: Int(frames), sampleRate: Double(sampleRate))
            return noErr
        }
        audio.attach(ringing)
        audio.connect(ringing, to: audio.mainMixerNode, format: playFormat)

        let format = input.outputFormat(forBus: 0)
        NSLog("[UniversalCall] microphone: %d channels at %.0f Hz", Int(format.channelCount), format.sampleRate)
        guard let converter = UniversalCallConverter(from: format) else { return nil }
        var seq: UInt32 = 0
        var level = MicrophoneLevel()
        // Each block leaves as a datagram right from the microphone's thread, like the other sound of Tandem: nothing waits for an
        // answer, a lost block is a short gap. Sent as messages, each waited for the one before, and the voice reached the phone late.
        input.installTap(onBus: 0, bufferSize: 480, format: format) { buffer, _ in
            guard let pcm = converter.convert(buffer) else { return }
            level.add(pcm)
            var offset = 0
            while offset < pcm.count {
                let end = limit > 0 ? min(offset + limit, pcm.count) : pcm.count
                try? engine.sendAudio(target: id, stream: PhoneSound.callMicStream, seq: seq, pcm: pcm.subdata(in: offset..<end))
                seq &+= 1
                offset = end
            }
        }
        do {
            try audio.start()
        } catch {
            NSLog("[UniversalCall] the audio did not start: %@", String(describing: error))
            input.removeTap(onBus: 0)
            return nil
        }
        return audio
    }

    private nonisolated static func tearDown(_ audio: AVAudioEngine) {
        audio.inputNode.removeTap(onBus: 0)
        audio.stop()
    }
}

/// How loud what leaves for the phone is, in the log every three seconds for the first half minute: a microphone that sends silence
/// (as one did, 2026-12-08) shows up there and not only on the other end of the call.
private struct MicrophoneLevel {
    private var peak = 0
    private var samples = 0
    private var reports = 0

    mutating func add(_ pcm: Data) {
        guard reports < 10 else { return }
        pcm.withUnsafeBytes { raw in
            for sample in raw.bindMemory(to: Int16.self) { peak = max(peak, abs(Int(sample))) }
        }
        samples += pcm.count / 2
        if samples >= 48_000 {
            NSLog("[UniversalCall] microphone peak over 3 s: %d of 32767", peak)
            peak = 0
            samples = 0
            reports += 1
        }
    }
}

/// The ringing tone of the Netherlands and most of Europe: 425 Hz, a second on and four off. Made on the audio thread; the switch is an
/// atomic so that thread never waits.
final class RingbackTone: Sendable {
    private let on = Atomic<Bool>(false)
    private let restart = Atomic<Bool>(false)
    private nonisolated(unsafe) var sample = 0

    var isOn: Bool { on.load(ordering: .relaxed) }

    func set(_ value: Bool) {
        if value, !isOn { restart.store(true, ordering: .relaxed) }
        on.store(value, ordering: .relaxed)
    }

    func fill(list: UnsafeMutablePointer<AudioBufferList>, frames: Int, sampleRate: Double) {
        let buffers = UnsafeMutableAudioBufferListPointer(list)
        guard let out = buffers.first?.mData?.assumingMemoryBound(to: Float.self) else { return }
        guard isOn else {
            for i in 0..<frames { out[i] = 0 }
            return
        }
        if restart.exchange(false, ordering: .relaxed) { sample = 0 }
        let period = Int(sampleRate * 5)
        let length = Int(sampleRate)
        // Ten milliseconds of fade at both ends of each beep: a square start clicks.
        let fade = sampleRate / 100
        for i in 0..<frames {
            let n = sample % period
            if n < length {
                let edge = min(Double(n), Double(length - n)) / fade
                out[i] = Float(sin(2 * .pi * 425 * Double(n) / sampleRate) * 0.15 * min(1, edge))
            } else {
                out[i] = 0
            }
            sample += 1
        }
    }
}
