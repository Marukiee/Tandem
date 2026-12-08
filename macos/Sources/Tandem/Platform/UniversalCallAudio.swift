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
@MainActor
final class UniversalCallAudio {
    private var audio: AVAudioEngine?
    private var sending: Task<Void, Never>?
    private var queue: AsyncStream<(UInt32, Data)>.Continuation?
    /// The phone that has the call here now.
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
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                Task { @MainActor [weak self] in
                    // The call may have moved back or ended while the question was open.
                    guard let self, self.device == id, self.audio == nil else { return }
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

        // The other person's voice: the same ring the other sound of a phone uses, filled from the network by `PhoneSound.sink`.
        let ring = SoundRing()
        let delay = PhoneSound.shared.delay
        ring.reset(channels: 1, sampleRate: Int(sampleRate), prebufferMs: delay.prebufferMs, maxMs: delay.maxMs, keepMs: delay.keepMs)
        guard let playFormat = AVAudioFormat(standardFormatWithSampleRate: Double(sampleRate), channels: 1) else {
            refused()
            return
        }
        let voice = AVAudioSourceNode(format: playFormat) { _, _, frames, list -> OSStatus in
            ring.fill(list: list, frames: Int(frames))
            return noErr
        }
        audio.attach(voice)
        audio.connect(voice, to: audio.mainMixerNode, format: playFormat)
        let tone = tone
        let ringing = AVAudioSourceNode(format: playFormat) { _, _, frames, list -> OSStatus in
            tone.fill(list: list, frames: Int(frames), sampleRate: Double(sampleRate))
            return noErr
        }
        audio.attach(ringing)
        audio.connect(ringing, to: audio.mainMixerNode, format: playFormat)

        let format = input.outputFormat(forBus: 0)
        guard let converter = UniversalCallConverter(from: format) else {
            refused()
            return
        }
        // One sender in order: separate tasks per buffer could overtake each other.
        let (stream, continuation) = AsyncStream<(UInt32, Data)>.makeStream(bufferingPolicy: .bufferingNewest(50))
        var seq: UInt32 = 0
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            guard let pcm = converter.convert(buffer) else { return }
            continuation.yield((seq, pcm))
            seq &+= 1
        }

        // Media of the same phone that played here gives way: the network side keeps one ring per phone.
        PhoneSound.shared.stop(device: id)
        PhoneSound.shared.sink.set(ring, stream: PhoneSound.callVoiceStream, for: id)
        do {
            try audio.start()
        } catch {
            NSLog("[UniversalCall] the audio did not start: %@", String(describing: error))
            input.removeTap(onBus: 0)
            continuation.finish()
            PhoneSound.shared.sink.set(nil, stream: 0, for: id)
            refused()
            return
        }
        self.audio = audio
        self.sampleRate = sampleRate
        queue = continuation
        device = id
        sending = Task {
            for await (number, pcm) in stream {
                try? await engine.sendCallAudioData(target: id, stream: PhoneSound.callMicStream, seq: number, data: pcm)
            }
        }
        started()
    }

    /// Stops playing and recording; the phone takes the call back when it hears that it moved back.
    func stop() {
        let id = device
        device = nil
        tone.set(false)
        audio?.inputNode.removeTap(onBus: 0)
        audio?.stop()
        audio = nil
        queue?.finish()
        queue = nil
        sending?.cancel()
        sending = nil
        // A fallback that only plays has a ring of its own there by now.
        if let id, !PhoneSound.shared.isPlaying(from: id) { PhoneSound.shared.sink.set(nil, stream: 0, for: id) }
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
