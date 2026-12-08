import AVFoundation
import Foundation
import TandemCore
import TandemLogic

/// Universal Call on this Mac: the microphone, sent into a call on a phone. It opens only once the phone says it reads the call
/// (`callAudioStart` on the voice stream), so it never runs for a phone that cannot. The phone turns its own microphone off and plays
/// these samples into the call, 16 kHz mono 16 bit (see `UniversalCallConverter`).
///
/// The microphone permission is asked the first time; Info.plist carries the reason (NSMicrophoneUsageDescription).
@MainActor
final class UniversalCallMic {
    private var audio: AVAudioEngine?
    private var sending: Task<Void, Never>?
    private var queue: AsyncStream<(UInt32, Data)>.Continuation?
    /// The phone that has this Mac's microphone now.
    private(set) var device: String?

    /// Starts sending to [id] on the microphone stream. [refused] runs when macOS does not give the microphone.
    func start(id: String, engine: TandemEngine, refused: @escaping @MainActor () -> Void) {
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
                    if granted { self.start(id: id, engine: engine, refused: refused) } else { refused() }
                }
            }
            return
        default:
            refused()
            return
        }
        let audio = AVAudioEngine()
        let input = audio.inputNode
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
        do {
            try audio.start()
        } catch {
            NSLog("[UniversalCall] the microphone did not start: %@", String(describing: error))
            input.removeTap(onBus: 0)
            continuation.finish()
            refused()
            return
        }
        self.audio = audio
        queue = continuation
        device = id
        sending = Task {
            for await (number, pcm) in stream {
                try? await engine.sendCallAudioData(target: id, stream: PhoneSound.callMicStream, seq: number, data: pcm)
            }
        }
    }

    /// Stops the microphone; the phone takes its own back when it hears that the call is back.
    func stop() {
        device = nil
        audio?.inputNode.removeTap(onBus: 0)
        audio?.stop()
        audio = nil
        queue?.finish()
        queue = nil
        sending?.cancel()
        sending = nil
    }
}
