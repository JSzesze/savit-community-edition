import AVFoundation
import Foundation

#if SAVIT_LOCAL_MEETING
import Speech
import FoundationModels

@available(macOS 26.0, *)
private func preparedTranscriber() async throws -> SpeechTranscriber {
    guard let locale = await SpeechTranscriber.supportedLocale(equivalentTo: .current) else {
        throw RecorderFailure.message("Apple Speech doesn’t support this Mac’s language.")
    }
    let transcriber = SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: [], attributeOptions: [])
    if await AssetInventory.status(forModules: [transcriber]) != .installed {
        do {
            try await AssetInventory.assetInstallationRequest(supporting: [transcriber])?.downloadAndInstall()
        } catch {
            throw RecorderFailure.message("Connect to the internet to download the Apple Speech language model, then retry.")
        }
    }
    guard await AssetInventory.status(forModules: [transcriber]) == .installed else {
        throw RecorderFailure.message("The Apple Speech model for this Mac’s language is unavailable.")
    }
    return transcriber
}

@available(macOS 26.0, *)
private func speechTurn(_ result: SpeechTranscriber.Result, index: Int) -> [String: Any]? {
    let text = String(result.text.characters).trimmingCharacters(in: .whitespacesAndNewlines)
    let start = result.range.start.seconds
    let end = result.range.end.seconds
    guard !text.isEmpty, start.isFinite, end.isFinite, start >= 0, end >= start else { return nil }
    return ["id": "turn-\(index)", "speaker": "", "start": start, "end": end, "text": text]
}

@available(macOS 26.0, *)
private func transcribe(_ path: String) async throws {
    let transcriber = try await preparedTranscriber()
    let file = try AVAudioFile(forReading: URL(fileURLWithPath: path))
    let analyzer = try await SpeechAnalyzer(inputAudioFile: file, modules: [transcriber], finishAfterFile: true)
    var turns: [[String: Any]] = []
    for try await result in transcriber.results where result.isFinal {
        if let turn = speechTurn(result, index: turns.count) { turns.append(turn) }
    }
    withExtendedLifetime(analyzer) {}
    emit("transcript", ["turns": turns, "text": turns.compactMap { $0["text"] as? String }.joined(separator: " "), "complete": true])
}

// The recording helper owns the WAV. This separate process tails the committed
// PCM frames from that journal, so recognition and asset preparation cannot
// stall the recorder. Read from byte 44 because the WAV header trails capture.
@available(macOS 26.0, *)
@MainActor private func transcribeLive(_ path: String, control: LiveSpeechControl) async throws {
    let transcriber = try await preparedTranscriber()
    let source = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: false)!
    guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber], considering: source),
          let converter = AVAudioConverter(from: source, to: format) else {
        throw RecorderFailure.message("Apple Speech couldn’t prepare the recording’s audio format.")
    }
    let analyzer = SpeechAnalyzer(modules: [transcriber])
    try await analyzer.prepareToAnalyze(in: format)
    let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingOldest(48))
    try await analyzer.start(inputSequence: stream)
    let input = try FileHandle(forReadingFrom: URL(fileURLWithPath: path))
    try input.seek(toOffset: 44)

    let feeder = Task { @MainActor in
        do {
            while !Task.isCancelled {
                let data = try input.read(upToCount: 6_400) ?? Data()
                if data.isEmpty {
                    if control.finished { break }
                    try await Task.sleep(for: .milliseconds(100))
                    continue
                }
                let frames = data.count / 2
                guard data.count.isMultiple(of: 2),
                      let pcm = AVAudioPCMBuffer(pcmFormat: source, frameCapacity: AVAudioFrameCount(frames)),
                      let samples = pcm.int16ChannelData?.pointee,
                      let converted = AVAudioPCMBuffer(pcmFormat: format,
                          frameCapacity: AVAudioFrameCount(ceil(Double(frames) * format.sampleRate / source.sampleRate) + 32)) else {
                    throw RecorderFailure.message("Apple Speech couldn’t read the live audio.")
                }
                pcm.frameLength = AVAudioFrameCount(frames)
                data.copyBytes(to: UnsafeMutableRawBufferPointer(start: samples, count: data.count))
                var supplied = false
                var error: NSError?
                let status = converter.convert(to: converted, error: &error) { _, state in
                    state.pointee = supplied ? .noDataNow : .haveData
                    defer { supplied = true }
                    return supplied ? nil : pcm
                }
                guard status != .error, error == nil else {
                    throw RecorderFailure.message("Apple Speech couldn’t convert the live audio.")
                }
                if converted.frameLength == 0 { continue }
                let frame = AnalyzerInput(buffer: converted)
                while !Task.isCancelled {
                    switch continuation.yield(frame) {
                    case .enqueued: break
                    case .terminated: throw CancellationError()
                    case .dropped:
                        try await Task.sleep(for: .milliseconds(25))
                        continue
                    @unknown default: throw CancellationError()
                    }
                    break
                }
            }
            continuation.finish()
            try await analyzer.finalizeAndFinishThroughEndOfInput()
        } catch {
            continuation.finish()
            await analyzer.cancelAndFinishNow()
            throw error
        }
    }
    defer { feeder.cancel(); continuation.finish(); try? input.close() }
    var turns: [[String: Any]] = []
    for try await result in transcriber.results where result.isFinal {
        guard let turn = speechTurn(result, index: turns.count) else { continue }
        turns.append(turn)
        emit("live_turn", ["turn": turn])
    }
    try await feeder.value
    emit("live_speech_finished", ["turns": turns])
}

@available(macOS 26.0, *)
@Generable
private struct InsightCard: Encodable {
    var title: String
    var text: String
    var kind: String
    var sources: [Int]
}

@available(macOS 26.0, *)
@Generable
private struct InsightResponse: Encodable {
    var cards: [InsightCard]
}

@available(macOS 26.0, *)
private func generate(_ prompt: String, instructions: String) async throws {
    guard SystemLanguageModel.default.isAvailable else {
        throw RecorderFailure.message("On-device insights require Apple Intelligence. Check System Settings → Apple Intelligence & Siri.")
    }
    let session = LanguageModelSession(instructions: instructions)
    let result = try await session.respond(to: prompt, generating: InsightResponse.self,
        options: GenerationOptions(maximumResponseTokens: 800))
    let data = try JSONEncoder().encode(result.content)
    let response = try JSONSerialization.jsonObject(with: data)
    emit("insights", ["response": response])
}
#endif

@MainActor final class LiveSpeechControl {
    private(set) var finished = false
    func finish() { finished = true }
}

@MainActor func runLiveSpeech(_ path: String, control: LiveSpeechControl) async {
    #if SAVIT_LOCAL_MEETING
    if #available(macOS 26.0, *) {
        do {
            try await transcribeLive(path, control: control)
        } catch let error as RecorderFailure {
            emit("processing_error", ["message": error.localizedDescription])
        } catch {
            emit("processing_error", ["message": "Apple Speech couldn’t finish the live transcript. The recording is saved separately."])
        }
        return
    }
    #endif
    emit("processing_error", ["message": "Live Apple Speech requires macOS 26 or later."])
}

func runLocalProcessing(_ command: [String: Any]) async {
    #if SAVIT_LOCAL_MEETING
    if #available(macOS 26.0, *) {
        do {
            if command["command"] as? String == "local_speech", let path = command["path"] as? String {
                try await transcribe(path)
            } else if let prompt = command["prompt"] as? String, let instructions = command["instructions"] as? String {
                try await generate(prompt, instructions: instructions)
            } else {
                throw RecorderFailure.message("The meeting processing request was invalid.")
            }
        } catch let error as RecorderFailure {
            emit("processing_error", ["message": error.localizedDescription])
        } catch {
            emit("processing_error", ["message": "On-device processing couldn’t finish. Try again from the recording."])
        }
        return
    }
    #endif
    emit("processing_error", ["message": "On-device meeting processing requires macOS 26 or later."])
}
