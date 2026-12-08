import AVFoundation
import Foundation
import TandemCore

/// The microphone of this Mac, sent into a call on a phone. While a call sits on this Mac (the person pressed "Move to Mac"),
/// the phone mutes its own microphone and plays this sound back into the call through the shell, so the person on the other
/// end hears the Mac. The samples leave as 16 kHz mono 16 bit, the rate the phone's back-into-the-call track is opened at.
///
/// The microphone permission is asked for once, when a call is moved; the Info.plist already carries it (NSMicrophoneUsageDescription).
@MainActor
final class CallMic {
    private var engine: AVAudioEngine?
    private var converter: AVAudioConverter?
    private var seq: UInt32 = 0
    private let lock = NSLock()

    /// Starts sending the microphone of this Mac to [id] on stream 21. Nothing happens when it already runs.
    func start(id: String, engine: TandemEngine) {
        guard self.engine == nil else { return }
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized: break
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { granted in
                if granted { Task { @MainActor [weak self] in self?.start(id: id, engine: engine) } }
            }
            return
        default: return
        }
        let audio = AVAudioEngine()
        let input = audio.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { return }
        let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000, interleaved: false,
                                   channelLayout: AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_Mono)!)
        guard let conv = AVAudioConverter(from: format, to: target) else { return }
        self.engine = audio
        converter = conv
        input.installTap(onBus: 0, bufferSize: 2048, format: format) { [weak self] buffer, _ in
            let mine = self
            Task { @MainActor in mine?.send(buffer, to: id, via: engine) }
        }
        runCatching { try audio.start() }
    }

    private func send(_ buffer: AVAudioPCMBuffer, to id: String, via engine: TandemEngine) {
        guard let conv = converter else { return }
        let frames = AVAudioFrameCount(Double(buffer.frameLength) * 16_000 / buffer.format.sampleRate) + 1
        guard let out = AVAudioPCMBuffer(pcmFormat: conv.outputFormat, frameCapacity: frames) else { return }
        var done = false
        var error: NSError?
        conv.convert(to: out, error: &error) { _, status in
            if done { status.pointee = .noDataNow; return nil }
            done = true
            status.pointee = .haveData
            return buffer
        }
        guard error == nil, let data = out.int16ChannelData else { return }
        let bytes = Data(bytes: data[0], count: Int(out.frameLength) * 2)
        guard !bytes.isEmpty else { return }
        lock.lock()
        let mine = seq
        seq &+= 1
        lock.unlock()
        Task { try? await engine.sendCallAudioData(target: id, stream: 21, seq: mine, data: bytes) }
    }

    /// Stops the microphone; the phone takes its own back.
    func stop() {
        let engine = self.engine
        self.engine = nil
        converter = nil
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
    }

    private func runCatching(_ block: () throws -> Void) {
        do { try block() } catch { NSLog("[CallMic] microphone did not start: %@", String(describing: error)) }
    }
}
