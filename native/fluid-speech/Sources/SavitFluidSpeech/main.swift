import Darwin
import FluidAudio
import Foundation

private struct Turn: Encodable {
    let id: String
    let speaker = ""
    let start: Double
    let end: Double
    let text: String

    enum CodingKeys: String, CodingKey { case id, speaker, start, end, text }
}

private struct Transcript: Encodable {
    let event = "transcript"
    let complete = true
    let text: String
    let turns: [Turn]
}

private struct Failure: Encodable {
    let event = "processing_error"
    let message: String
}

private struct Request: Decodable {
    let command: String
    let path: String
    let model: String
}

private func emit(_ response: some Encodable) throws {
    let output = FileHandle.standardOutput
    try output.write(contentsOf: JSONEncoder().encode(response))
    try output.write(contentsOf: Data([10]))
}

// Split only at a word boundary so a subword piece stays with its word.
// Pauses and sentence boundaries keep Seek and insight evidence useful.
private func timedTurns(_ result: ASRResult) -> [Turn] {
    var turns: [Turn] = []
    var text = ""
    var start = 0.0
    var end = 0.0

    func appendTurn() {
        let line = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if !line.isEmpty {
            turns.append(Turn(id: "turn-\(turns.count)", start: start, end: end, text: line))
        }
        text = ""
    }

    for token in result.tokenTimings ?? [] {
        guard token.startTime.isFinite, token.endTime.isFinite,
              token.startTime >= 0, token.endTime >= token.startTime else { continue }
        let piece = token.token.replacingOccurrences(of: "▁", with: " ")
        let wordBoundary = piece.first?.isWhitespace == true
        if wordBoundary && (end - start >= 12 || token.startTime - end > 1.2 || text.last.map { ".!?".contains($0) } == true) {
            appendTurn()
        }
        if text.isEmpty {
            start = token.startTime
            end = token.endTime
        }
        text += piece
        end = max(end, token.endTime)
    }
    appendTurn()
    return turns
}

do {
    guard let line = readLine(), line.utf8.count <= 64 * 1024,
          let request = try? JSONDecoder().decode(Request.self, from: Data(line.utf8)),
          request.command == "transcribe_fluid", request.path.hasPrefix("/"),
          request.model.hasPrefix("/") else {
        try emit(Failure(message: "Savit couldn’t read the Fluid Speech Pro request."))
        Darwin.exit(2)
    }
    let model = URL(fileURLWithPath: request.model, isDirectory: true)
    let models = try await AsrModels.load(from: model, version: .fluidParakeetPro)
    let engine = AsrManager()
    try await engine.initialize(models: models)
    let result = try await engine.transcribe(URL(fileURLWithPath: request.path))
    try emit(Transcript(text: result.text, turns: timedTurns(result)))
} catch {
    // Underlying model errors may contain private recording paths.
    try? emit(Failure(message: "Fluid Speech Pro couldn’t finish transcription. Try again or reinstall the model in Settings."))
    Darwin.exit(1)
}
