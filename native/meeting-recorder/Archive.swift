import Foundation
import Darwin

enum RecorderFailure: Error, LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let value) = self { return value }; return nil }
}

/// A small PCM WAV journal. The header is checkpointed while recording; after a
/// crash the actual file length, rather than the stale RIFF header, is authority.
final class RecordingArchive {
    static let sampleRate = 16_000
    let directory: URL
    let audioURL: URL
    private let file: FileHandle
    private var lock: Int32 = -1
    private(set) var bytes: UInt64 = 0
    private var finished = false
    let startedAt: Double
    var duration: Double { Double(bytes) / Double(Self.sampleRate * 2) }

    init(directory: URL) throws {
        self.directory = directory
        self.audioURL = directory.appendingPathComponent("audio.wav")
        self.startedAt = Date().timeIntervalSince1970
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700])
        let values = try directory.resourceValues(forKeys: [.isSymbolicLinkKey])
        guard values.isSymbolicLink != true else { throw RecorderFailure.message("Recording directory must not be a symbolic link.") }
        lock = Darwin.open(directory.appendingPathComponent("capture.lock").path, O_RDWR | O_CREAT | O_NOFOLLOW, 0o600)
        guard lock >= 0, flock(lock, LOCK_EX | LOCK_NB) == 0 else {
            if lock >= 0 { Darwin.close(lock); lock = -1 }
            throw RecorderFailure.message("This recording is already open in another recorder.")
        }
        let descriptor = Darwin.open(audioURL.path, O_RDWR | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
        guard descriptor >= 0 else {
            flock(lock, LOCK_UN); Darwin.close(lock); lock = -1
            throw RecorderFailure.message("A recording already exists at this destination. Its audio was preserved.")
        }
        file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        do { try file.write(contentsOf: Self.header(bytes: 0)); try writeJournal(state: "recording") }
        catch { file.closeFile(); flock(lock, LOCK_UN); Darwin.close(lock); lock = -1; throw error }
    }

    func append(_ data: Data) throws {
        guard !finished else { return }
        // WAV RIFF uses 32-bit lengths. End capture before exceeding its format.
        guard bytes + UInt64(data.count) <= UInt64(UInt32.max) - 36 else {
            throw RecorderFailure.message("The recording reached the WAV file limit. Audio has been saved.")
        }
        try file.seekToEnd(); try file.write(contentsOf: data); bytes += UInt64(data.count)
    }
    func checkpoint() throws {
        guard !finished else { return }
        try file.seek(toOffset: 0); try file.write(contentsOf: Self.header(bytes: bytes))
        try file.synchronize(); try writeJournal(state: "recording")
    }
    func snapshot(to destination: URL, from seconds: Double) throws -> (Double, Double) {
        guard !finished, seconds.isFinite else { throw RecorderFailure.message("No active recording is available to snapshot.") }
        guard destination.deletingLastPathComponent().standardizedFileURL == directory.standardizedFileURL else {
            throw RecorderFailure.message("Transcript snapshots must stay inside their recording directory.")
        }
        let start = min(bytes, UInt64(max(0, min(seconds, duration)) * Double(Self.sampleRate * 2)) & ~UInt64(1))
        let count = bytes - start
        let descriptor = Darwin.open(destination.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)
        guard descriptor >= 0 else { throw RecorderFailure.message("A transcript snapshot already exists at this path.") }
        let output = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        let input = try FileHandle(forReadingFrom: audioURL)
        defer { try? output.close(); try? input.close() }
        try output.write(contentsOf: Self.header(bytes: count))
        try input.seek(toOffset: 44 + start)
        var remaining = count
        while remaining > 0 {
            guard let data = try input.read(upToCount: Int(min(remaining, 64 * 1024))), !data.isEmpty else {
                throw RecorderFailure.message("Could not read the captured audio snapshot.")
            }
            try output.write(contentsOf: data); remaining -= UInt64(data.count)
        }
        try output.synchronize()
        return (Double(start) / Double(Self.sampleRate * 2), Double(count) / Double(Self.sampleRate * 2))
    }
    func finish(interrupted: Bool) throws {
        guard !finished else { return }
        try checkpoint(); try writeJournal(state: interrupted ? "interrupted" : "complete")
        finished = true; try file.close()
        if lock >= 0 { flock(lock, LOCK_UN); Darwin.close(lock); lock = -1 }
    }
    private func writeJournal(state: String) throws {
        let value: [String: Any] = ["version": 1, "state": state, "path": audioURL.path,
            "startedAt": startedAt, "duration": duration, "bytes": bytes]
        let url = directory.appendingPathComponent("capture.json")
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys]).write(to: url, options: .atomic)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }
    deinit {
        if !finished { try? file.synchronize() }
        if lock >= 0 { flock(lock, LOCK_UN); Darwin.close(lock) }
    }
    static func recover(directory: URL) throws -> (URL, Double)? {
        let url = directory.appendingPathComponent("audio.wav")
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        let lock = Darwin.open(directory.appendingPathComponent("capture.lock").path, O_RDWR | O_CREAT | O_NOFOLLOW, 0o600)
        guard lock >= 0 else { throw RecorderFailure.message("Could not open the recording lock.") }
        defer { flock(lock, LOCK_UN); Darwin.close(lock) }
        guard flock(lock, LOCK_EX | LOCK_NB) == 0 else { throw RecorderFailure.message("This recording is still being captured.") }
        let descriptor = Darwin.open(url.path, O_RDWR | O_NOFOLLOW)
        guard descriptor >= 0 else { throw RecorderFailure.message("Could not open the saved audio.") }
        let file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
        defer { try? file.close() }
        let length = try file.seekToEnd()
        guard length >= 44, length - 44 <= UInt64(UInt32.max) - 36 else {
            throw RecorderFailure.message("The saved audio has an unsupported WAV length.")
        }
        try file.seek(toOffset: 0)
        let prefix = try file.read(upToCount: 44) ?? Data()
        guard prefix.count == 44, String(data: prefix.prefix(4), encoding: .ascii) == "RIFF",
            String(data: prefix[8..<12], encoding: .ascii) == "WAVE",
            prefix[20] == 1, prefix[22] == 1, prefix[34] == 16 else {
            throw RecorderFailure.message("The saved file is not a Savit PCM recording.")
        }
        let bytes = (length - 44) & ~UInt64(1)
        try file.truncate(atOffset: bytes + 44)
        try file.seek(toOffset: 0); try file.write(contentsOf: header(bytes: bytes)); try file.synchronize()
        let journalURL = directory.appendingPathComponent("capture.json")
        var journal = (try? JSONSerialization.jsonObject(with: Data(contentsOf: journalURL))) as? [String: Any] ?? [:]
        if journal["state"] as? String != "complete" { journal["state"] = "interrupted" }
        journal["version"] = 1; journal["path"] = url.path; journal["bytes"] = bytes
        journal["duration"] = Double(bytes) / Double(sampleRate * 2)
        try JSONSerialization.data(withJSONObject: journal, options: [.sortedKeys]).write(to: journalURL, options: .atomic)
        return (url, Double(bytes) / Double(sampleRate * 2))
    }
    static func header(bytes: UInt64) -> Data {
        var result = Data()
        func word<T: FixedWidthInteger>(_ value: T) { var little = value.littleEndian; withUnsafeBytes(of: &little) { result.append(contentsOf: $0) } }
        result.append(contentsOf: "RIFF".utf8); word(UInt32(bytes + 36)); result.append(contentsOf: "WAVEfmt ".utf8)
        word(UInt32(16)); word(UInt16(1)); word(UInt16(1)); word(UInt32(sampleRate)); word(UInt32(sampleRate * 2))
        word(UInt16(2)); word(UInt16(16)); result.append(contentsOf: "data".utf8); word(UInt32(bytes))
        return result
    }
}


/// Independent host clocks map to one timeline. A 350 ms holdback lets both
/// sources arrive before each frame is written. Late/missing input is reported.
struct AudioMixer {
    static let frameSize = 1_600
    let origin: Double
    private(set) var nextFrame = 0
    private var microphone: [Int: [Float]] = [:]
    private var system: [Int: [Float]] = [:]
    private var lastSample = 0
    init(origin: Double) { self.origin = origin }
    mutating func append(_ samples: [Float], at time: Double, mic: Bool) throws {
        let position = ((time - origin) * Double(RecordingArchive.sampleRate)).rounded()
        guard position.isFinite, position > Double(Int.min / 2), samples.count <= 160_000,
            position < Double((nextFrame + 100) * Self.frameSize) else {
            throw RecorderFailure.message("An audio source clock changed. The captured audio was preserved.")
        }
        let start = Int(position)
        guard nextFrame <= 2 || samples.isEmpty || start + samples.count > nextFrame * Self.frameSize else {
            throw RecorderFailure.message((mic ? "Microphone" : "Mac audio") + " processing fell behind. Some audio may be missing.")
        }
        lastSample = max(lastSample, start + samples.count)
        for (offset, sample) in samples.enumerated() {
            let position = start + offset
            guard position >= nextFrame * Self.frameSize else { continue }
            let frame = position / Self.frameSize, index = position % Self.frameSize
            if mic {
                if microphone[frame] == nil { microphone[frame] = Array(repeating: 0, count: Self.frameSize) }
                microphone[frame]![index] = sample.isFinite ? sample : 0
            } else {
                if system[frame] == nil { system[frame] = Array(repeating: 0, count: Self.frameSize) }
                system[frame]![index] = sample.isFinite ? sample : 0
            }
        }
    }
    mutating func drain(through time: Double) -> Data {
        let position = max(0, time - origin) * 10
        guard position.isFinite else { return Data() }
        let target = max(nextFrame, Int(min(Double(nextFrame + 20), position)))
        var result = Data()
        for _ in nextFrame..<target { result.append(pop(count: Self.frameSize)) }
        return result
    }
    mutating func finish() -> Data {
        var result = Data()
        while nextFrame * Self.frameSize < lastSample { result.append(pop(count: min(Self.frameSize, lastSample - nextFrame * Self.frameSize))) }
        return result
    }
    private mutating func pop(count: Int) -> Data {
        let mic = microphone.removeValue(forKey: nextFrame), mac = system.removeValue(forKey: nextFrame)
        var result = Data(capacity: count * 2)
        for index in 0..<count {
            let sample = max(-1, min(1, (mic?[index] ?? 0) + (mac?[index] ?? 0)))
            var value = Int16((sample * 32767).rounded()).littleEndian
            withUnsafeBytes(of: &value) { result.append(contentsOf: $0) }
        }
        nextFrame += 1; return result
    }
}
