import Foundation
import AVFoundation
import ScreenCaptureKit
import CoreMedia

/// Capture adapters never write to disk or wait for the UI. Conversion owns a
/// bounded queue; format changes rebuild the resampler rather than misread bytes.
final class PCMConversion: @unchecked Sendable {
    let mic: Bool
    var output: (([Float], Double, Bool) -> Void)?
    var failed: ((String) -> Void)?
    private let queue: DispatchQueue
    private let slots = DispatchSemaphore(value: 24)
    private var converter: AVAudioConverter?
    private var inputFormat: AVAudioFormat?
    private let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000, channels: 1, interleaved: false)!
    init(mic: Bool) { self.mic = mic; queue = DispatchQueue(label: mic ? "savit.mic.convert" : "savit.system.convert") }
    func enqueue(_ buffer: AVAudioPCMBuffer, at time: Double) {
        guard slots.wait(timeout: .now()) == .success else { failed?("Audio processing fell behind. Some audio may be missing."); return }
        guard let copy = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: buffer.frameLength) else { slots.signal(); return }
        copy.frameLength = buffer.frameLength
        let source = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: buffer.audioBufferList))
        let destination = UnsafeMutableAudioBufferListPointer(copy.mutableAudioBufferList)
        for index in 0..<min(source.count, destination.count) {
            if let from = source[index].mData, let to = destination[index].mData {
                memcpy(to, from, Int(min(source[index].mDataByteSize, destination[index].mDataByteSize)))
            }
        }
        queue.async { [self] in
            defer { slots.signal() }
            if inputFormat != copy.format { converter = AVAudioConverter(from: copy.format, to: target); inputFormat = copy.format }
            guard let converter, let converted = AVAudioPCMBuffer(pcmFormat: target,
                frameCapacity: AVAudioFrameCount(ceil(Double(copy.frameLength) * 16_000 / copy.format.sampleRate)) + 128) else {
                failed?("Could not convert the audio source."); return
            }
            var error: NSError?, supplied = false
            let status = converter.convert(to: converted, error: &error) { _, state in
                if supplied { state.pointee = .noDataNow; return nil }
                supplied = true; state.pointee = .haveData; return copy
            }
            guard error == nil, status != .error else { failed?("Audio source conversion stopped."); return }
            if let samples = converted.floatChannelData?[0], converted.frameLength > 0 {
                output?(Array(UnsafeBufferPointer(start: samples, count: Int(converted.frameLength))), time, mic)
            }
        }
    }
    func finish() { queue.sync {} }
}

final class MicrophoneCapture {
    private let engine = AVAudioEngine()
    let conversion = PCMConversion(mic: true)
    private var installed = false
    var running: Bool { engine.isRunning }
    func start() throws {
        let node = engine.inputNode, format = node.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw RecorderFailure.message("No microphone is available.") }
        node.installTap(onBus: 0, bufferSize: 2048, format: format) { [conversion] buffer, time in
            let hostTime = time.isHostTimeValid ? AVAudioTime.seconds(forHostTime: time.hostTime) : captureClock() - Double(buffer.frameLength) / buffer.format.sampleRate
            conversion.enqueue(buffer, at: hostTime)
        }
        installed = true
        do { try engine.start() } catch { stop(); throw error }
    }
    func stop() {
        if installed { engine.inputNode.removeTap(onBus: 0); installed = false }
        engine.stop(); conversion.finish()
    }
    deinit { stop() }
}

@available(macOS 13.0, *) final class SystemCapture: NSObject, SCStreamOutput, SCStreamDelegate {
    let conversion = PCMConversion(mic: false)
    private var stream: SCStream?
    private let queue = DispatchQueue(label: "savit.system.capture")
    var failed: ((String) -> Void)?
    func start() async throws {
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        try Task.checkCancellation()
        guard let display = content.displays.first else { throw RecorderFailure.message("No display is available for Mac audio capture.") }
        let filter = SCContentFilter(display: display, excludingWindows: [])
        let config = SCStreamConfiguration()
        config.capturesAudio = true; config.excludesCurrentProcessAudio = true
        config.sampleRate = 48_000; config.channelCount = 2
        config.width = 2; config.height = 2; config.minimumFrameInterval = CMTime(seconds: 1, preferredTimescale: 1)
        let stream = SCStream(filter: filter, configuration: config, delegate: self)
        try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
        self.stream = stream
        try await stream.startCapture()
    }
    func stop() async {
        if let stream { try? await stream.stopCapture() }
        stream = nil; queue.sync {}; conversion.finish()
    }
    func stream(_ stream: SCStream, didStopWithError error: Error) { failed?("Mac audio stopped: " + error.localizedDescription) }
    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .audio, sampleBuffer.isValid,
            let description = CMSampleBufferGetFormatDescription(sampleBuffer),
            let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(description),
            let format = AVAudioFormat(streamDescription: asbd) else { return }
        let list = AudioBufferList.allocate(maximumBuffers: Int(format.channelCount))
        defer { list.unsafeMutablePointer.deallocate() }
        var block: CMBlockBuffer?
        let status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(sampleBuffer, bufferListSizeNeededOut: nil,
            bufferListOut: list.unsafeMutablePointer, bufferListSize: AudioBufferList.sizeInBytes(maximumBuffers: Int(format.channelCount)),
            blockBufferAllocator: kCFAllocatorDefault, blockBufferMemoryAllocator: kCFAllocatorDefault,
            flags: UInt32(kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment), blockBufferOut: &block)
        guard status == noErr, let buffer = AVAudioPCMBuffer(pcmFormat: format, bufferListNoCopy: list.unsafePointer, deallocator: nil) else { return }
        buffer.frameLength = AVAudioFrameCount(CMSampleBufferGetNumSamples(sampleBuffer))
        let stamp = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sampleBuffer))
        conversion.enqueue(buffer, at: stamp.isFinite && stamp > 0 ? stamp : captureClock() - Double(buffer.frameLength) / format.sampleRate)
    }
}

func captureClock() -> Double { AVAudioTime.seconds(forHostTime: mach_absolute_time()) }
