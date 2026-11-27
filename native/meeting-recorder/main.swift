import AppKit
import AVFoundation
import Foundation
import Darwin

// JSON lines are the sole protocol. Diagnostics never include captured content.
private let protocolOutputLock = NSLock()
func emit(_ event: String, _ values: [String: Any] = [:]) {
    var value = values; value["event"] = event
    guard let data = try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]) else { return }
    protocolOutputLock.lock(); defer { protocolOutputLock.unlock() }
    FileHandle.standardOutput.write(data); FileHandle.standardOutput.write(Data([10]))
}

@MainActor final class RecorderService: NSObject, AVAudioPlayerDelegate {
    private var archive: RecordingArchive?
    private var mixer: AudioMixer?
    private var mic: MicrophoneCapture?
    private var system: SystemCapture?
    private var generation = 0
    private var startTask: Task<Void, Never>?
    private var stopRequested = false
    private var stopping = false
    private var quitting = false
    private var timer: Timer?
    private var ticks = 0
    private var lastTick = 0.0
    private var micHealth = "Not recording"
    private var systemHealth = "Not recording"
    private var micLevel = 0.0
    private var systemLevel = 0.0
    private var player: AVAudioPlayer?
    private var playbackTimer: Timer?
    private var playbackSeekID: UInt64 = 0
    private var transcription: SonioxTranscriber?
    private var localProcessing: Task<Void, Never>?
    private var liveSpeech: LiveSpeechControl?
    private let synthetic = CommandLine.arguments.contains("--synthetic")
    private var syntheticSpeech: [Float]?

    func command(_ value: [String: Any]) {
        guard let command = value["command"] as? String else { emitError("Missing recorder command."); return }
        do {
            switch command {
            case "start":
                guard let path = value["directory"] as? String, path.hasPrefix("/") else { throw RecorderFailure.message("A private absolute recording directory is required.") }
                try start(directory: URL(fileURLWithPath: path, isDirectory: true))
            case "stop": Task { await stop(interrupted: false) }
            case "snapshot":
                guard let archive, let path = value["path"] as? String else { throw RecorderFailure.message("No recording is available to snapshot.") }
                let from = (value["from_seconds"] as? NSNumber)?.doubleValue ?? 0
                let (start, duration) = try archive.snapshot(to: URL(fileURLWithPath: path), from: from)
                emit("snapshot", ["path": path, "start": start, "duration": duration])
            case "recover":
                guard archive == nil, let path = value["directory"] as? String, path.hasPrefix("/") else { throw RecorderFailure.message("Stop the active recording before recovering saved audio.") }
                if let (url, duration) = try RecordingArchive.recover(directory: URL(fileURLWithPath: path, isDirectory: true)) {
                    emit("recovered", ["path": url.path, "duration": duration])
                } else { throw RecorderFailure.message("No saved audio was found at this destination.") }
            case "play":
                guard archive == nil, let path = value["path"] as? String else { throw RecorderFailure.message("Stop recording before playing audio.") }
                try play(path: path, position: (value["position"] as? NSNumber)?.doubleValue ?? 0,
                    seekID: (value["seek_id"] as? NSNumber)?.uint64Value ?? 0)
            case "transcribe":
                guard let path = value["path"] as? String, let key = value["api_key"] as? String,
                    let model = value["model"] as? String else {
                    emit("transcription_error", ["message": "A Soniox API key is required."]); return
                }
                let audioURL = URL(fileURLWithPath: path)
                transcription?.cancel()
                do {
                    transcription = try SonioxTranscriber(path: audioURL, key: key, model: model,
                        captured: archive?.audioURL.standardizedFileURL == audioURL.standardizedFileURL,
                        checkpoint: value["checkpoint"] as? Bool ?? true,
                        followsRecording: value["follow_recording"] as? Bool == true)
                } catch { emit("transcription_error", ["message": error.localizedDescription]) }
            case "local_speech", "local_insights":
                guard archive == nil, localProcessing == nil else {
                    emit("processing_error", ["message": "This recorder is already working."]); return
                }
                localProcessing = Task {
                    defer { localProcessing = nil }
                    await runLocalProcessing(value)
                }
            case "local_live_speech":
                guard archive == nil, localProcessing == nil, let path = value["path"] as? String else {
                    emit("processing_error", ["message": "The live speech helper is already working."]); return
                }
                let control = LiveSpeechControl()
                liveSpeech = control
                localProcessing = Task {
                    defer { liveSpeech = nil; localProcessing = nil }
                    await runLiveSpeech(path, control: control)
                }
            case "finish_live_speech":
                liveSpeech?.finish()
                transcription?.finish()
            case "pause": player?.pause(); playbackTimer?.invalidate(); playbackStatus()
            case "seek":
                if let player, let position = (value["position"] as? NSNumber)?.doubleValue, position.isFinite {
                    playbackSeekID = (value["seek_id"] as? NSNumber)?.uint64Value ?? 0
                    player.currentTime = max(0, min(player.duration, position)); playbackStatus()
                }
            case "shutdown":
                quitting = true
                Task {
                    await stop(interrupted: true)
                    while stopping { try? await Task.sleep(nanoseconds: 10_000_000) }
                    Darwin.exit(0)
                }
            default: throw RecorderFailure.message("Unknown recorder command.")
            }
        } catch { emitError(error.localizedDescription) }
    }

    private func start(directory: URL) throws {
        guard archive == nil, !stopping, !quitting else { throw RecorderFailure.message("A recording is already running or finishing.") }
        player?.stop(); playbackTimer?.invalidate(); player = nil
        let archive = try RecordingArchive(directory: directory)
        self.archive = archive; stopRequested = false; generation += 1
        let captureGeneration = generation
        micHealth = "Starting microphone"; systemHealth = "Starting Mac audio"; micLevel = 0; systemLevel = 0
        if synthetic {
            if let path = ProcessInfo.processInfo.environment["SAVIT_SYNTHETIC_AUDIO"] {
                let fixture = try AVAudioFile(forReading: URL(fileURLWithPath: path))
                guard fixture.length > 0, fixture.length <= 16_000 * 120,
                      fixture.processingFormat.sampleRate == 16_000,
                      fixture.processingFormat.channelCount == 1,
                      let buffer = AVAudioPCMBuffer(pcmFormat: fixture.processingFormat,
                          frameCapacity: AVAudioFrameCount(fixture.length)) else {
                    throw RecorderFailure.message("Synthetic speech requires a short 16 kHz mono file.")
                }
                try fixture.read(into: buffer)
                guard let channel = buffer.floatChannelData?.pointee else {
                    throw RecorderFailure.message("Synthetic speech fixture could not be read.")
                }
                syntheticSpeech = Array(UnsafeBufferPointer(start: channel, count: Int(buffer.frameLength)))
            }
            mixer = AudioMixer(origin: captureClock()); lastTick = captureClock(); ticks = 0
            micHealth = "Synthetic microphone"; systemHealth = "Synthetic Mac audio"
            timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
                Task { @MainActor in self?.tick() }
            }
            emit("started", ["path": archive.audioURL.path, "duration": 0, "microphone": micHealth, "system_audio": systemHealth])
            return
        }
        startTask = Task { [weak self] in
            guard let self else { return }
            let authorized: Bool
            switch AVCaptureDevice.authorizationStatus(for: .audio) {
            case .authorized: authorized = true
            case .notDetermined: authorized = await AVCaptureDevice.requestAccess(for: .audio)
            default: authorized = false
            }
            guard self.generation == captureGeneration, !self.stopRequested else { return }
            guard authorized else {
                self.emitError("Allow Savit microphone access in System Settings → Privacy & Security → Microphone.")
                await self.stop(interrupted: true); return
            }
            do {
                self.mixer = AudioMixer(origin: captureClock())
                let mic = MicrophoneCapture(); self.mic = mic
                self.configure(mic.conversion, generation: captureGeneration)
                try mic.start(); self.micHealth = "Capturing"
                self.lastTick = captureClock(); self.ticks = 0
                self.timer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
                    Task { @MainActor in self?.tick() }
                }
                emit("started", ["path": archive.audioURL.path, "duration": 0,
                    "microphone": self.micHealth, "system_audio": self.systemHealth])
                let system = SystemCapture(); self.system = system
                self.configure(system.conversion, generation: captureGeneration)
                system.failed = { [weak self] message in
                    Task { @MainActor in
                        guard let self, self.generation == captureGeneration, !self.stopRequested else { return }
                        self.systemHealth = message; self.progress()
                    }
                }
                do {
                    try await system.start()
                    guard self.generation == captureGeneration, !self.stopRequested else { await system.stop(); return }
                    self.systemHealth = "Capturing"; self.progress()
                } catch {
                    guard self.generation == captureGeneration, !self.stopRequested else { await system.stop(); return }
                    await system.stop(); self.system = nil
                    self.systemHealth = "Unavailable · microphone only. Check Screen & System Audio Recording permission."
                    self.progress()
                }
            } catch {
                self.emitError("Microphone capture could not start: " + error.localizedDescription)
                await self.stop(interrupted: true)
            }
        }
    }
    private func configure(_ conversion: PCMConversion, generation: Int) {
        let microphoneSource = conversion.mic
        conversion.output = { [weak self] samples, time, mic in
            DispatchQueue.main.async { self?.receive(samples, time: time, mic: mic, generation: generation) }
        }
        conversion.failed = { [weak self] message in
            Task { @MainActor in
                guard let self, self.generation == generation else { return }
                if microphoneSource { self.micHealth = message } else { self.systemHealth = message }
                self.progress()
            }
        }
    }
    private func receive(_ samples: [Float], time: Double, mic: Bool, generation: Int) {
        guard self.generation == generation, archive != nil else { return }
        do {
            try mixer?.append(samples, at: time, mic: mic)
            let rms = sqrt(samples.reduce(0.0) { $0 + Double($1 * $1) } / Double(max(1, samples.count)))
            if mic { micLevel = min(1, rms * 4) } else { systemLevel = min(1, rms * 4) }
        } catch {
            if mic { micHealth = error.localizedDescription } else { systemHealth = error.localizedDescription }
        }
    }
    private func tick() {
        guard let archive, !stopping else { return }
        let now = captureClock()
        if now - lastTick > 3 {
            emitError("Capture was interrupted by sleep or an unresponsive audio clock. Saved audio is retained.")
            Task { await stop(interrupted: true) }; return
        }
        lastTick = now; ticks += 1
        do {
            if let mic, !mic.running { micHealth = "Microphone stopped · check audio input" }
            if synthetic, let origin = mixer?.origin {
                let frameStart = (ticks - 1) * AudioMixer.frameSize
                let samples = (0..<AudioMixer.frameSize).map { index -> Float in
                    if let speech = syntheticSpeech {
                        let frame = frameStart + index
                        return frame < speech.count ? speech[frame] : 0
                    }
                    return Float(sin(Double(frameStart + index) * 2.0 * Double.pi * 440.0 / 16_000.0) * 0.2)
                }
                try mixer?.append(samples, at: origin + Double(frameStart) / 16_000, mic: true)
                micLevel = 0.55; systemLevel = 0
            }
            if let data = mixer?.drain(through: now - 0.35) { try archive.append(data) }
            if ticks % 10 == 0 { try archive.checkpoint() }
            progress()
        } catch { emitError("Audio could not be saved: " + error.localizedDescription); Task { await stop(interrupted: true) } }
    }
    private func progress() {
        guard let archive else { return }
        emit("progress", ["duration": archive.duration, "microphone": micHealth, "system_audio": systemHealth,
            "mic_level": micLevel, "system_level": systemLevel])
    }
    private func stop(interrupted: Bool) async {
        guard !stopping else { return }
        stopRequested = true; startTask?.cancel(); stopping = true; timer?.invalidate(); timer = nil
        guard let archive else { stopping = false; return }
        mic?.stop()
        if let system { await system.stop() }
        // Conversion callbacks must finish enqueueing before the final mixed
        // frame drains; yield to MainActor work already submitted by adapters.
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            DispatchQueue.main.async { continuation.resume() }
        }
        var finalInterrupted = interrupted
        do {
            if let data = mixer?.finish() { try archive.append(data) }
            try archive.finish(interrupted: interrupted)
        } catch { finalInterrupted = true; emitError("Could not finalize audio: " + error.localizedDescription) }
        transcription?.finish()
        generation += 1; mic = nil; system = nil; mixer = nil; self.archive = nil; startTask = nil; stopping = false
        emit("stopped", ["path": archive.audioURL.path, "duration": archive.duration, "interrupted": finalInterrupted])
    }
    private func play(path: String, position: Double, seekID: UInt64) throws {
        guard position.isFinite else { throw RecorderFailure.message("Invalid playback position.") }
        let next = try AVAudioPlayer(contentsOf: URL(fileURLWithPath: path))
        next.isMeteringEnabled = true
        if synthetic { next.volume = 0 }
        next.delegate = self; next.prepareToPlay(); next.currentTime = max(0, min(next.duration, position))
        player?.stop(); player = next; playbackSeekID = seekID
        guard next.play() else { throw RecorderFailure.message("Audio playback could not start.") }
        playbackTimer?.invalidate()
        playbackTimer = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.playbackStatus() }
        }
        playbackStatus()
    }
    private func playbackStatus() {
        guard let player else { return }
        player.updateMeters()
        let power = (0..<player.numberOfChannels).map { player.averagePower(forChannel: $0) }.max() ?? -160
        let level = player.isPlaying ? min(1, pow(10, Double(power) / 20) * 4) : 0
        emit("playback", ["position": player.currentTime, "duration": player.duration, "playing": player.isPlaying, "level": level, "seek_id": playbackSeekID])
    }
    nonisolated func audioPlayerDidFinishPlaying(_ player: AVAudioPlayer, successfully flag: Bool) {
        Task { @MainActor [weak self] in
            guard let self, self.player === player else { return }
            emit("playback", ["position": flag ? player.duration : player.currentTime, "duration": player.duration, "playing": false, "level": 0, "seek_id": self.playbackSeekID])
            self.playbackTimer?.invalidate()
        }
    }
    private func emitError(_ message: String) { emit("error", ["message": message]) }
}

func runSelfTest() throws {
    let suppliedDirectory: URL? = {
        guard let index = CommandLine.arguments.firstIndex(of: "--directory"), CommandLine.arguments.indices.contains(index + 1) else { return nil }
        return URL(fileURLWithPath: CommandLine.arguments[index + 1], isDirectory: true)
    }()
    let directory = suppliedDirectory ?? FileManager.default.temporaryDirectory.appendingPathComponent("savit-recorder-test-" + UUID().uuidString)
    defer { if suppliedDirectory == nil { try? FileManager.default.removeItem(at: directory) } }
    var archive: RecordingArchive? = try RecordingArchive(directory: directory)
    var mixer = AudioMixer(origin: 100)
    let radiansPerSample = 2.0 * Double.pi * 440.0 / 16_000.0
    let tone: [Float] = (0..<16_000).map { Float(sin(Double($0) * radiansPerSample) * 0.2) }
    try mixer.append(tone, at: 100, mic: true)
    try mixer.append(tone, at: 100, mic: false)
    try archive!.append(mixer.finish())
    let slice = directory.appendingPathComponent("chunk.wav")
    let (start, duration) = try archive!.snapshot(to: slice, from: 0.5)
    guard abs(start - 0.5) < 0.001, abs(duration - 0.5) < 0.001 else { throw RecorderFailure.message("Snapshot duration did not match captured bytes.") }
    // Simulate a process dying with a stale zero-length WAV header.
    archive = nil
    guard let (url, recoveredDuration) = try RecordingArchive.recover(directory: directory), abs(recoveredDuration - 1) < 0.001 else {
        throw RecorderFailure.message("Interrupted WAV recovery failed.")
    }
    let file = try AVAudioFile(forReading: url)
    guard file.length == 16_000 else { throw RecorderFailure.message("Recovered audio was not playable.") }
    var transcript = SpeechTranscript()
    transcript.apply(["tokens": [["text": "Hello", "start_ms": 0, "end_ms": 400, "speaker": "1", "is_final": true],
        ["text": " world", "start_ms": 450, "end_ms": 800, "speaker": "1", "is_final": false]]])
    guard transcript.payload(complete: false, includeProvisional: true)["text"] as? String == "Hello world",
        transcript.payload(complete: false, includeProvisional: false)["text"] as? String == "Hello" else {
        throw RecorderFailure.message("Final and provisional transcript state diverged.")
    }
    transcript.apply(["tokens": [["text": " world", "start_ms": 450, "end_ms": 800, "speaker": "1", "is_final": true],
        ["text": "Hi", "start_ms": 900, "end_ms": 1200, "speaker": "2", "is_final": true]]])
    guard (transcript.payload(complete: true, includeProvisional: false)["turns"] as? [[String: Any]])?.count == 2 else {
        throw RecorderFailure.message("Diarized transcript turns were not grouped correctly.")
    }
    var sealed = SpeechTranscript()
    sealed.apply(["tokens": (0..<20).map { index in ["text": "word ", "start_ms": index * 1000,
        "end_ms": index * 1000 + 500, "speaker": "1", "is_final": true] as [String: Any] }])
    let prior = sealed.payload(complete: false, includeProvisional: false)["turns"] as! [[String: Any]]
    sealed.apply(["tokens": (20..<30).map { index in ["text": "new ", "start_ms": index * 1000,
        "end_ms": index * 1000 + 500, "speaker": "1", "is_final": true] as [String: Any] }])
    let appended = sealed.payload(complete: false, includeProvisional: false)["turns"] as! [[String: Any]]
    guard prior.count == 3, appended.count == 4,
        try JSONSerialization.data(withJSONObject: Array(prior.dropLast()), options: [.sortedKeys])
            == JSONSerialization.data(withJSONObject: Array(appended.prefix(prior.count - 1)), options: [.sortedKeys]) else {
        throw RecorderFailure.message("Sealed transcript evidence changed when more final tokens arrived.")
    }
    var punctuation = SpeechTranscript()
    punctuation.apply(["tokens": [["text": "Hello", "start_ms": 0, "end_ms": 400, "speaker": "1", "is_final": true],
        ["text": " ", "is_final": true], ["text": "world", "start_ms": 500, "end_ms": 800, "speaker": "1", "is_final": true],
        ["text": "!", "is_final": true], ["text": " ", "is_final": true]]])
    let punctuationResult = punctuation.payload(complete: true, includeProvisional: false)
    guard punctuationResult["text"] as? String == "Hello world! ",
        (punctuationResult["turns"] as? [[String: Any]])?.first?["text"] as? String == "Hello world! " else {
        throw RecorderFailure.message("Untimed whitespace or punctuation was lost from the transcript.")
    }
    emit("self_test", ["passed": true, "path": url.path, "directory": directory.path,
        "duration": recoveredDuration, "snapshot_duration": duration, "frames": file.length])
}

if CommandLine.arguments.contains("--self-test") {
    do { try runSelfTest(); Darwin.exit(0) }
    catch { emit("error", ["message": error.localizedDescription]); Darwin.exit(1) }
}

signal(SIGPIPE, SIG_IGN)
let application = NSApplication.shared
application.setActivationPolicy(.prohibited)
let service = MainActor.assumeIsolated { RecorderService() }
let signals = [SIGTERM, SIGINT].map { number -> DispatchSourceSignal in
    signal(number, SIG_IGN)
    let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
    source.setEventHandler { Task { @MainActor in service.command(["command": "shutdown"]) } }; source.resume(); return source
}
DispatchQueue.global(qos: .userInitiated).async {
    while let line = readLine(strippingNewline: true) {
        guard line.utf8.count <= 64 * 1024, let data = line.data(using: .utf8),
            let command = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else {
            emit("error", ["message": "Invalid recorder command."]); continue
        }
        DispatchQueue.main.async { service.command(command) }
    }
    DispatchQueue.main.async { service.command(["command": "shutdown"]) }
}
application.run()
