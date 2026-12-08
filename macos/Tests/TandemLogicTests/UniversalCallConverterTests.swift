import AVFoundation
import Testing
import TandemLogic

@Suite struct UniversalCallConverterTests {
    /// A tone like a Mac microphone gives it: float samples at [rate] on [channels] channels.
    private func tone(rate: Double, channels: AVAudioChannelCount, frames: AVAudioFrameCount) -> AVAudioPCMBuffer {
        let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: channels)!
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frames)!
        buffer.frameLength = frames
        for channel in 0..<Int(channels) {
            for i in 0..<Int(frames) { buffer.floatChannelData![channel][i] = sinf(Float(i) * 0.05) * 0.5 }
        }
        return buffer
    }

    @Test func aMicrophoneAt48kHzBecomes16BitAt16kHz() throws {
        let input = tone(rate: 48_000, channels: 1, frames: 4800)
        let converter = try #require(UniversalCallConverter(from: input.format))
        // A third of the frames, two bytes each. The resampler holds back a few milliseconds of its filter (about 110 frames here),
        // which is a delay, not a loss.
        var bytes = Data()
        for _ in 0..<5 { bytes.append(try #require(converter.convert(input))) }
        let frames = bytes.count / 2
        #expect(abs(frames - 5 * 1600) < 240, "got \(frames) frames")
        let samples = bytes.withUnsafeBytes { Array($0.bindMemory(to: Int16.self)) }
        #expect(samples.contains { abs(Int($0)) > 8000 }, "a tone at half strength has samples far from zero")
    }

    @Test func twoChannelsAreMixedToOne() throws {
        let input = tone(rate: 44_100, channels: 2, frames: 4410)
        let converter = try #require(UniversalCallConverter(from: input.format))
        let bytes = try #require(converter.convert(input))
        #expect(bytes.count > 2000)
    }

    @Test func withVoiceProcessingOnlyTheFirstOfManyChannelsCounts() throws {
        // How the voice processing of macOS hands over the microphone: nine channels, the voice in the first, the rest silent.
        let layout = AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_DiscreteInOrder | 9)!
        let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channelLayout: layout)
        let input = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4800)!
        input.frameLength = 4800
        for channel in 0..<9 {
            for i in 0..<4800 { input.floatChannelData![channel][i] = channel == 0 ? sinf(Float(i) * 0.05) * 0.5 : 0 }
        }
        let converter = try #require(UniversalCallConverter(from: format))
        var bytes = Data()
        for _ in 0..<3 { bytes.append(try #require(converter.convert(input))) }
        let samples = bytes.withUnsafeBytes { Array($0.bindMemory(to: Int16.self)) }
        #expect(samples.contains { abs(Int($0)) > 12000 }, "the voice keeps its strength, it is not divided over nine channels")
    }

    @Test func anEmptyBufferGivesNothing() throws {
        let input = tone(rate: 48_000, channels: 1, frames: 0)
        let converter = try #require(UniversalCallConverter(from: input.format))
        #expect(converter.convert(input) == nil)
    }
}
