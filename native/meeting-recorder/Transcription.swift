import Foundation

struct SpeechToken {
    let text: String
    let speaker: String
    let start: Double
    let end: Double
    let final: Bool
    let timed: Bool
    init?(_ value: [String: Any]) {
        guard let text = value["text"] as? String, !text.isEmpty, text.utf8.count < 128_000,
            value["translation_status"] as? String != "translation",
            !["<end>", "<fin>"].contains(text) else { return nil }
        self.text = text
        speaker = value["speaker"] as? String ?? "Unknown"
        let startMs = (value["start_ms"] as? NSNumber)?.doubleValue
        let endMs = (value["end_ms"] as? NSNumber)?.doubleValue
        timed = startMs != nil && endMs != nil
        start = max(0, (startMs ?? 0) / 1000)
        end = max(start, (endMs ?? start * 1000) / 1000)
        final = value["is_final"] as? Bool ?? false
        guard start.isFinite, end.isFinite, end <= 18_001 else { return nil }
    }
}

struct SpeechTranscript {
    private(set) var finalized: [SpeechToken] = []
    private(set) var provisional: [SpeechToken] = []
    private(set) var endpoints: Set<Int> = []
    mutating func apply(_ response: [String: Any], sealEndpoints: Bool = false) {
        provisional = []
        for value in response["tokens"] as? [[String: Any]] ?? [] {
            if sealEndpoints, value["text"] as? String == "<end>", value["is_final"] as? Bool == true {
                endpoints.insert(finalized.count)
                continue
            }
            guard let token = SpeechToken(value) else { continue }
            if token.final {
                // Soniox sends each final token exactly once. Whitespace and
                // punctuation can lack timestamps and must not be deduplicated
                // by a made-up zero timestamp, which would join words together.
                finalized.append(token)
            } else { provisional.append(token) }
        }
    }
    func payload(complete: Bool, includeProvisional: Bool) -> [String: Any] {
        let tokens = finalized + (includeProvisional ? provisional : [])
        var turns: [[String: Any]] = []
        var sealed = 0
        var canExtendTurn = true
        // Evidence turns contain finalized tokens only. Provisional text is a
        // display affordance and must never become cloud AI source evidence.
        for (index, token) in finalized.enumerated() {
            if endpoints.contains(index) {
                sealed = turns.count
                canExtendTurn = false
            }
            if token.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !token.timed {
                if canExtendTurn, let index = turns.indices.last {
                    turns[index]["text"] = (turns[index]["text"] as? String ?? "") + token.text
                }
                continue
            }
            if canExtendTurn, let last = turns.last,
                last["speaker"] as? String == token.speaker,
                let start = last["start"] as? Double, token.start - start < 8.0,
                let end = last["end"] as? Double, token.start <= end + 1.2 {
                let index = turns.count - 1
                turns[index]["text"] = (last["text"] as? String ?? "") + token.text
                turns[index]["end"] = max(end, token.end)
            } else {
                turns.append(["id": "turn-\(turns.count)", "speaker": token.speaker,
                    "start": token.start, "end": token.end, "text": token.text])
            }
            canExtendTurn = true
        }
        var payload: [String: Any] = ["text": tokens.map(\.text).joined(), "turns": turns, "complete": complete]
        if endpoints.contains(finalized.count) { sealed = turns.count }
        if !endpoints.isEmpty { payload["sealed_turns"] = max(sealed, turns.count - 1) }
        return payload
    }
}

/// Network failure cannot stop capture. The sender tails the journaled WAV,
/// using constant-size reads instead of accumulating an in-memory audio queue.
/// The ephemeral key is connection-only and never enters transcript metadata.
@MainActor final class SonioxTranscriber {
    private let path: URL
    private let session: URLSession
    private let socket: URLSessionWebSocketTask
    private let checkpoint: Bool
    private let followsRecording: Bool
    private var sender: Task<Void, Never>?
    private var receiver: Task<Void, Never>?
    private var timeout: Task<Void, Never>?
    private var input: FileHandle?
    private var offset: UInt64 = 44
    private var ending: Bool
    private var ended = false
    private var transcript = SpeechTranscript()
    private var lastPersisted = Date.distantPast

    init(path: URL, key: String, model: String, captured: Bool, checkpoint: Bool = true, followsRecording: Bool = false) throws {
        guard !key.isEmpty, key.utf8.count <= 256,
            ["stt-rt-v5", "stt-rt-v6"].contains(model) else {
            throw RecorderFailure.message("A valid Soniox API key and realtime model are required.")
        }
        self.path = path; ending = !(captured || followsRecording); self.checkpoint = checkpoint
        self.followsRecording = followsRecording
        let input = try FileHandle(forReadingFrom: path)
        let header = try input.read(upToCount: 44) ?? Data()
        guard header == RecordingArchive.header(bytes: header.count == 44 ? UInt64(header[40]) | UInt64(header[41]) << 8 | UInt64(header[42]) << 16 | UInt64(header[43]) << 24 : 0) else {
            try? input.close(); throw RecorderFailure.message("Live transcription requires Savit's 16 kHz mono PCM audio.")
        }
        self.input = input
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 30; configuration.timeoutIntervalForResource = 18_060
        session = URLSession(configuration: configuration)
        var request = URLRequest(url: URL(string: "wss://stt-rt.soniox.com/transcribe-websocket")!)
        request.setValue("Bearer " + key, forHTTPHeaderField: "Authorization")
        socket = session.webSocketTask(with: request)
        socket.maximumMessageSize = 16 * 1024 * 1024
        socket.resume()
        sender = Task { [weak self] in
            guard let self else { return }
            do {
                let config: [String: Any] = ["model": model, "audio_format": "pcm_s16le",
                    "sample_rate": 16_000, "num_channels": 1,
                    "enable_speaker_diarization": true, "enable_endpoint_detection": true]
                let data = try JSONSerialization.data(withJSONObject: config)
                try await self.send(.string(String(decoding: data, as: UTF8.self)))
                self.receive()
                try await self.pump()
            } catch is CancellationError {} catch { self.fail("Soniox connection failed. Audio is retained; retry transcription.") }
        }
    }
    func finish() { ending = true }
    func cancel() {
        ended = true; sender?.cancel(); receiver?.cancel(); timeout?.cancel()
        socket.cancel(with: .goingAway, reason: nil); session.invalidateAndCancel()
        try? input?.close(); input = nil
    }
    private func pump() async throws {
        let clock = ContinuousClock(), began = ContinuousClock.now
        while !Task.isCancelled, !ended {
            let attributes = try FileManager.default.attributesOfItem(atPath: path.path)
            let available = (attributes[.size] as? NSNumber)?.uint64Value ?? 44
            if available > offset {
                guard let input else { return }
                let count = Int(min(available - offset, 8_000)) & ~1
                if count > 0 {
                    try input.seek(toOffset: offset)
                    let data = try input.read(upToCount: count) ?? Data()
                    if !data.isEmpty {
                        try await send(.data(data)); offset += UInt64(data.count)
                        // Pace saved/recovered sources as a realtime stream.
                        // Live capture naturally follows this same clock.
                        let nanos = Int64(offset - 44) * 1_000_000_000 / 32_000
                        try await clock.sleep(until: began.advanced(by: .nanoseconds(nanos)))
                        continue
                    }
                }
            }
            if ending {
                // Soniox explicitly requires an empty TEXT frame. Empty binary
                // frames are audio chunks and never finish the transcription.
                try await send(.string(""))
                timeout = Task { [weak self] in
                    do { try await Task.sleep(nanoseconds: 60_000_000_000) } catch { return }
                    self?.fail("Soniox did not finish transcription. Audio and recognized text are retained; retry transcription.")
                }
                return
            }
            try await Task.sleep(nanoseconds: 100_000_000)
        }
    }
    private func send(_ message: URLSessionWebSocketTask.Message) async throws {
        let socket = self.socket
        try await withThrowingTaskGroup(of: Void.self) { group in
            group.addTask { try await socket.send(message) }
            group.addTask {
                try await Task.sleep(nanoseconds: 10_000_000_000)
                socket.cancel(with: .goingAway, reason: nil)
                throw RecorderFailure.message("Soniox connection stalled.")
            }
            defer { group.cancelAll() }
            _ = try await group.next()
        }
    }
    private func receive() {
        receiver = Task { [weak self] in
            guard let self else { return }
            do {
                while !Task.isCancelled, !self.ended {
                    let message = try await self.socket.receive()
                    let data: Data
                    switch message {
                    case .data(let bytes): data = bytes
                    case .string(let text): data = Data(text.utf8)
                    @unknown default: continue
                    }
                    guard let response = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { continue }
                    if response["error_code"] != nil {
                        // Do not forward raw request/header/provider bodies to
                        // the UI or logs; they may contain sensitive context.
                        let kind = (response["error_type"] as? String ?? "provider_error")
                            .filter { $0.isLetter || $0.isNumber || $0 == "_" }.prefix(80)
                        self.fail("Soniox transcription failed (\(kind)). Audio is retained; retry transcription.")
                        return
                    }
                    let oldTokenCount = self.transcript.finalized.count
                    let oldEndpointCount = self.transcript.endpoints.count
                    self.transcript.apply(response, sealEndpoints: self.followsRecording)
                    let complete = response["finished"] as? Bool == true
                    if complete && self.followsRecording && !self.ending {
                        self.fail("Soniox ended before the recording stopped. You can transcribe the saved audio after Stop.")
                        return
                    }
                    if complete || Date().timeIntervalSince(self.lastPersisted) > 1 {
                        let persisted = self.persist(complete: complete); self.lastPersisted = Date()
                        if complete && !persisted { self.cancel(); return }
                    }
                    if self.followsRecording {
                        if complete || oldTokenCount != self.transcript.finalized.count
                            || oldEndpointCount != self.transcript.endpoints.count {
                            emit(complete ? "live_speech_finished" : "live_speech_snapshot",
                                self.transcript.payload(complete: complete, includeProvisional: false))
                        }
                    } else {
                        emit("transcript", self.transcript.payload(complete: complete, includeProvisional: !complete))
                    }
                    if complete { self.cancel(); return }
                }
            } catch is CancellationError {} catch {
                if !self.ended { self.fail("Soniox disconnected. Audio and recognized text are retained; retry transcription.") }
            }
        }
    }
    @discardableResult private func persist(complete: Bool) -> Bool {
        guard checkpoint else { return true }
        var value = transcript.payload(complete: complete, includeProvisional: false)
        value["provider"] = "soniox"
        value["formatVersion"] = 1
        let destination = path.deletingLastPathComponent().appendingPathComponent("transcript.json")
        do {
            try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]).write(to: destination, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: destination.path)
            return true
        } catch {
            emit("transcription_error", ["message": "Recognized text could not be checkpointed locally. Audio is retained."])
            return false
        }
    }
    private func fail(_ message: String) {
        guard !ended else { return }
        persist(complete: false); emit("transcription_error", ["message": message]); cancel()
    }
}
