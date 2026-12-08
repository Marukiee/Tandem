import AVFoundation

/// Universal Call: turns what a Mac's microphone gives (any rate, float samples, one or more channels) into what the phone plays into
/// the call: 16 kHz, mono, 16 bit. The first version converted to float and then asked for 16 bit samples, which do not exist in a float
/// buffer, so it sent nothing at all; the test checks that bytes come out.
///
/// Used from the microphone's own thread, one buffer after the other: an `AVAudioConverter` keeps state between buffers.
public final class UniversalCallConverter {
    public static let sampleRate: Double = 16_000
    private let converter: AVAudioConverter
    private let output: AVAudioFormat

    public init?(from input: AVAudioFormat) {
        guard input.sampleRate > 0, input.channelCount > 0,
              let output = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: Self.sampleRate, channels: 1, interleaved: true),
              let converter = AVAudioConverter(from: input, to: output)
        else { return nil }
        if input.channelCount > 2 {
            // With the voice processing of macOS on, the microphone comes in with many channels and only the first holds the voice;
            // mixed down, the voice drowned in the empty ones and nobody heard it (2026-12-08). So that one alone.
            converter.downmix = false
            converter.channelMap = [0]
        } else {
            // A stereo microphone is mixed down, not cut to its first channel.
            converter.downmix = true
        }
        self.converter = converter
        self.output = output
    }

    /// The samples of [buffer] as little-endian 16 bit at 16 kHz, or nil when nothing came out.
    public func convert(_ buffer: AVAudioPCMBuffer) -> Data? {
        guard buffer.frameLength > 0 else { return nil }
        let capacity = AVAudioFrameCount(Double(buffer.frameLength) * Self.sampleRate / buffer.format.sampleRate) + 32
        guard let out = AVAudioPCMBuffer(pcmFormat: output, frameCapacity: capacity) else { return nil }
        var given = false
        var error: NSError?
        let status = converter.convert(to: out, error: &error) { _, state in
            if given {
                state.pointee = .noDataNow
                return nil
            }
            given = true
            state.pointee = .haveData
            return buffer
        }
        guard status != .error, error == nil, out.frameLength > 0, let samples = out.int16ChannelData else { return nil }
        return Data(bytes: samples[0], count: Int(out.frameLength) * MemoryLayout<Int16>.size)
    }
}
