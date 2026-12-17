// marsmelo-listen: on-device speech-to-text sidecar for Marsmelo.
//
// Protocol (line-delimited JSON on stdout):
//   {"type":"ready"} {"type":"partial","text":...,"stable":bool} {"type":"final","text":...}
//   {"type":"level","rms":0..1} {"type":"error","message":...}
// Commands on stdin: "stop\n" (finish, emit final, exit) and "cancel\n" (exit quietly).
// Args: --locale en-US (default: current locale).
//
// Extra modes (see Permissions.swift and Continuous.swift):
//   --permissions           print {"type":"permissions","mic":S,"speech":S} and exit; never prompts.
//   --request-permissions   trigger the system prompts for microphone and speech recognition
//                           (so Marsmelo shows in the Privacy lists), then print the same line.
//                           S is one of notDetermined | denied | restricted | authorized.
//   --record                speech-server mode: record the mic to a WAV file for the app to send to an
//                           OpenAI-compatible /v1/audio/transcriptions server (see Record.swift).
//   --continuous            call mode: listen until told to stop. Events (one JSON per line):
//        {"type":"state","state":"starting|listening|muted|restarting|unavailable","detail":"..."}
//        {"type":"partial","text":"...","gen":N}   live transcript of the segment in progress
//        {"type":"segment","text":"...","gen":N}   a segment closed by the recogniser (timeout or
//                                                  proactive restart); the text is final and a
//                                                  new segment (gen N+1) has already started
//        {"type":"level","rms":0..1}               mic level, about 15 per second (0 while muted)
//        {"type":"error","message":"...","code":"...","fatal":true|false}
//     stdin commands: "commit" (the app took the utterance: drop the current segment, start a
//     fresh one), "mute" / "unmute" (stop hearing; discards the segment), "stop"/"cancel" (exit).
//   Error codes: mic_denied, mic_restricted, speech_denied, speech_restricted, speech_unavailable,
//   speech_no_ondevice, no_input.

import AVFoundation
import Foundation
import Speech

// MARK: - output

let outLock = NSLock()
func emit(_ obj: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: obj, options: [.withoutEscapingSlashes]) else { return }
    outLock.lock()
    defer { outLock.unlock() }
    var d = data
    d.append(0x0A)
    FileHandle.standardOutput.write(d)
}

func fail(_ message: String, code: String? = nil) -> Never {
    var o: [String: Any] = ["type": "error", "message": message, "fatal": true]
    if let code { o["code"] = code }
    emit(o)
    exit(1)
}

// MARK: - args

func parseLocale() -> Locale {
    let args = CommandLine.arguments
    if let i = args.firstIndex(of: "--locale"), i + 1 < args.count, !args[i + 1].isEmpty {
        return Locale(identifier: args[i + 1].replacingOccurrences(of: "_", with: "-"))
    }
    return Locale.current
}

// MARK: - level meter

final class LevelMeter {
    private var last = Date.distantPast
    /// While true (muted) the meter reports silence.
    var silent = false
    func feed(_ buffer: AVAudioPCMBuffer) {
        let now = Date()
        guard now.timeIntervalSince(last) >= 1.0 / 15.0 else { return }
        last = now
        if silent { emit(["type": "level", "rms": 0]); return }
        guard let ch = buffer.floatChannelData, buffer.frameLength > 0 else { return }
        let n = Int(buffer.frameLength)
        let p = ch[0]
        var sum: Float = 0
        for i in 0..<n { sum += p[i] * p[i] }
        let rms = (sum / Float(n)).squareRoot()
        let db = 20 * log10(max(rms, 1e-7))
        let norm = max(0, min(1, (db + 55) / 55))
        emit(["type": "level", "rms": (Double(norm) * 1000).rounded() / 1000])
    }
}

// MARK: - permissions

func ensureMicrophone() async {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: return
    case .denied:
        fail("Microphone access is denied. Allow Marsmelo in System Settings > Privacy & Security > Microphone.", code: "mic_denied")
    case .restricted:
        fail("Microphone access is restricted on this Mac.", code: "mic_restricted")
    case .notDetermined:
        emit(["type": "status", "text": "Waiting for microphone permission…"])
        let ok: Bool = await withTaskGroup(of: Bool.self) { group in
            group.addTask { await AVCaptureDevice.requestAccess(for: .audio) }
            group.addTask { try? await Task.sleep(nanoseconds: 30_000_000_000); return false }
            let first = await group.next() ?? false
            group.cancelAll()
            return first
        }
        if !ok { fail("Microphone permission was not granted. Allow Marsmelo in System Settings > Privacy & Security > Microphone.", code: "mic_denied") }
    @unknown default:
        fail("Could not determine microphone permission.")
    }
}

// MARK: - engine

protocol Backend: AnyObject {
    func start() async throws
    func finish() async      // finish and emit final
    func cancel()
}

/// Shared microphone capture. `sink` receives each buffer on the audio thread.
final class Mic {
    let engine = AVAudioEngine()
    let meter = LevelMeter()
    var inputFormat: AVAudioFormat!
    func start(_ sink: @escaping (AVAudioPCMBuffer) -> Void) throws {
        let input = engine.inputNode
        let fmt = input.outputFormat(forBus: 0)
        guard fmt.sampleRate > 0, fmt.channelCount > 0 else {
            throw NSError(domain: "marsmelo", code: 1, userInfo: [NSLocalizedDescriptionKey: "No microphone input is available."])
        }
        inputFormat = fmt
        input.installTap(onBus: 0, bufferSize: 2048, format: fmt) { [meter] buf, _ in
            meter.feed(buf)
            sink(buf)
        }
        engine.prepare()
        try engine.start()
    }
    func stop() {
        if engine.isRunning { engine.stop() }
        engine.inputNode.removeTap(onBus: 0)
    }
}

// MARK: - SpeechAnalyzer backend (macOS 26+)

@available(macOS 26.0, *)
final class AnalyzerBackend: Backend {
    let locale: Locale
    let mic = Mic()
    var transcriber: SpeechTranscriber!
    var analyzer: SpeechAnalyzer!
    var builder: AsyncStream<AnalyzerInput>.Continuation!
    var converter: AVAudioConverter?
    var targetFormat: AVAudioFormat!
    var resultsTask: Task<Void, Never>?
    var finalized = ""
    var volatile = ""
    let lock = NSLock()

    init(locale: Locale) { self.locale = locale }

    /// Returns nil when this backend cannot serve the locale.
    static func make(locale: Locale) async -> AnalyzerBackend? {
        guard SpeechTranscriber.isAvailable else { return nil }
        guard await SpeechTranscriber.supportedLocale(equivalentTo: locale) != nil else { return nil }
        return AnalyzerBackend(locale: locale)
    }

    func start() async throws {
        let supported = await SpeechTranscriber.supportedLocale(equivalentTo: locale) ?? locale
        let t = SpeechTranscriber(locale: supported, transcriptionOptions: [], reportingOptions: [.volatileResults], attributeOptions: [])
        transcriber = t
        // Download the on-device model on first use of a language.
        if let req = try await AssetInventory.assetInstallationRequest(supporting: [t]) {
            emit(["type": "status", "text": "Downloading speech model…"])
            try await req.downloadAndInstall()
        }
        analyzer = SpeechAnalyzer(modules: [t])
        guard let fmt = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [t]) else {
            throw NSError(domain: "marsmelo", code: 2, userInfo: [NSLocalizedDescriptionKey: "No compatible audio format for speech analysis."])
        }
        targetFormat = fmt
        let (stream, cont) = AsyncStream<AnalyzerInput>.makeStream()
        builder = cont

        resultsTask = Task { [weak self] in
            guard let self else { return }
            do {
                for try await r in t.results {
                    let text = String(r.text.characters)
                    let combined = self.ingest(text, final: r.isFinal)
                    emit(["type": "partial", "text": combined, "stable": false])
                }
            } catch {
                emit(["type": "error", "message": "Speech recognition failed: \(error.localizedDescription)"])
            }
        }
        try await analyzer.start(inputSequence: stream)

        try mic.start { [weak self] buf in self?.feed(buf) }
        converter = AVAudioConverter(from: mic.inputFormat, to: targetFormat)
        emit(["type": "ready"])
    }

    func ingest(_ text: String, final: Bool) -> String {
        lock.lock()
        defer { lock.unlock() }
        if final {
            finalized += (finalized.isEmpty || text.hasPrefix(" ") ? "" : " ") + text
            volatile = ""
        } else {
            volatile = text
        }
        return combined()
    }

    func combined() -> String {
        let a = finalized.trimmingCharacters(in: .whitespacesAndNewlines)
        let b = volatile.trimmingCharacters(in: .whitespacesAndNewlines)
        return [a, b].filter { !$0.isEmpty }.joined(separator: " ")
    }

    func feed(_ buf: AVAudioPCMBuffer) {
        guard let converter else { return }
        let ratio = targetFormat.sampleRate / buf.format.sampleRate
        let cap = AVAudioFrameCount(Double(buf.frameLength) * ratio) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: cap) else { return }
        var consumed = false
        var err: NSError?
        converter.convert(to: out, error: &err) { _, status in
            if consumed { status.pointee = .noDataNow; return nil }
            consumed = true
            status.pointee = .haveData
            return buf
        }
        if err == nil, out.frameLength > 0 { builder.yield(AnalyzerInput(buffer: out)) }
    }

    func finish() async {
        mic.stop()
        builder?.finish()
        // Bound finalisation so Stop never hangs.
        await withTaskGroup(of: Void.self) { group in
            group.addTask { try? await self.analyzer.finalizeAndFinishThroughEndOfInput() }
            group.addTask { try? await Task.sleep(nanoseconds: 6_000_000_000) }
            _ = await group.next()
            group.cancelAll()
        }
        // Give the results loop a moment to drain.
        await withTaskGroup(of: Void.self) { group in
            group.addTask { await self.resultsTask?.value }
            group.addTask { try? await Task.sleep(nanoseconds: 1_500_000_000) }
            _ = await group.next()
            group.cancelAll()
        }
        let text = lock.withLock { combined() }
        emit(["type": "final", "text": text])
    }

    func cancel() {
        mic.stop()
        builder?.finish()
        resultsTask?.cancel()
    }
}

// MARK: - SFSpeechRecognizer fallback

final class LegacyBackend: Backend {
    let locale: Locale
    let mic = Mic()
    var recognizer: SFSpeechRecognizer!
    var request: SFSpeechAudioBufferRecognitionRequest!
    var task: SFSpeechRecognitionTask?
    var latest = ""
    var done = false
    let lock = NSLock()
    var doneContinuation: CheckedContinuation<Void, Never>?

    init(locale: Locale) { self.locale = locale }

    func start() async throws {
        let status: SFSpeechRecognizerAuthorizationStatus = await withCheckedContinuation { c in
            SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0) }
        }
        switch status {
        case .authorized: break
        case .denied: fail("Speech recognition is denied. Allow Marsmelo in System Settings > Privacy & Security > Speech Recognition.", code: "speech_denied")
        case .restricted: fail("Speech recognition is restricted on this Mac.", code: "speech_restricted")
        default: fail("Speech recognition permission was not granted.", code: "speech_denied")
        }
        guard let r = SFSpeechRecognizer(locale: locale) ?? SFSpeechRecognizer() else {
            fail("Speech recognition does not support the locale \(locale.identifier).")
        }
        guard r.isAvailable else { fail("Speech recognition is not available right now.") }
        guard r.supportsOnDeviceRecognition else {
            fail("On-device speech recognition is not available for \(locale.identifier). Marsmelo never sends audio off this Mac.")
        }
        recognizer = r
        let req = SFSpeechAudioBufferRecognitionRequest()
        req.requiresOnDeviceRecognition = true
        req.shouldReportPartialResults = true
        request = req
        task = r.recognitionTask(with: req) { [weak self] result, error in
            guard let self else { return }
            if let result {
                self.lock.lock()
                self.latest = result.bestTranscription.formattedString
                let text = self.latest
                self.lock.unlock()
                if !result.isFinal {
                    // A word with a confidence is one the recogniser has settled on.
                    let stable = (result.bestTranscription.segments.last?.confidence ?? 0) > 0
                    emit(["type": "partial", "text": text, "stable": stable])
                }
                if result.isFinal { self.markDone() }
            } else if error != nil {
                self.markDone()
            }
        }
        try mic.start { [weak self] buf in self?.request.append(buf) }
        emit(["type": "ready"])
    }

    func park(_ c: CheckedContinuation<Void, Never>) {
        lock.lock()
        if done { lock.unlock(); c.resume() } else { doneContinuation = c; lock.unlock() }
    }

    func markDone() {
        lock.lock()
        done = true
        let c = doneContinuation
        doneContinuation = nil
        lock.unlock()
        c?.resume()
    }

    func finish() async {
        mic.stop()
        request?.endAudio()
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                await withCheckedContinuation { (c: CheckedContinuation<Void, Never>) in
                    self.park(c)
                }
            }
            group.addTask { try? await Task.sleep(nanoseconds: 4_000_000_000) }
            _ = await group.next()
            group.cancelAll()
        }
        let text = lock.withLock { latest }
        emit(["type": "final", "text": text])
    }

    func cancel() {
        mic.stop()
        task?.cancel()
    }
}

// MARK: - control

final class Controller: @unchecked Sendable {
    var backend: Backend?
    var starting = true
    var pending: String?
    let lock = NSLock()
    var finishing = false

    func command(_ cmd: String) {
        lock.lock()
        guard let b = backend else {
            // Not up yet: remember the first command and act as soon as we are.
            lock.unlock()
            // Nothing captured yet, so there is nothing to finish.
            if cmd == "stop" { emit(["type": "final", "text": ""]) }
            exit(0)
        }
        if finishing { lock.unlock(); return }
        finishing = true
        lock.unlock()
        run(cmd, b)
    }

    func run(_ cmd: String, _ b: Backend) {
        if cmd == "cancel" {
            b.cancel()
            exit(0)
        }
        Task {
            await b.finish()
            exit(0)
        }
    }

    func attach(_ b: Backend) {
        lock.lock()
        backend = b
        let p = pending
        if p != nil { finishing = true }
        lock.unlock()
        if let p { run(p, b) }
    }
}

let controller = Controller()
/// Call mode registers here to receive "commit", "mute" and "unmute".
nonisolated(unsafe) var extraCommandHandler: ((String) -> Void)?

func startStdinReader() {
    let t = Thread {
        while let line = readLine(strippingNewline: true) {
            let cmd = line.trimmingCharacters(in: .whitespaces).lowercased()
            if cmd == "stop" || cmd == "cancel" { controller.command(cmd) }
            else if let h = extraCommandHandler { h(cmd) }
        }
        // stdin closed: the app is gone. Quit quietly.
        controller.command("cancel")
        exit(0)
    }
    t.stackSize = 1 << 20
    t.start()
}

signal(SIGPIPE, SIG_IGN)
signal(SIGTERM) { _ in exit(0) }
startStdinReader()

if CommandLine.arguments.contains("--permissions") || CommandLine.arguments.contains("--request-permissions") {
    Task {
        await reportPermissions(request: CommandLine.arguments.contains("--request-permissions"))
        exit(0)
    }
    dispatchMain()
}

if CommandLine.arguments.contains("--continuous") {
    Task { await runContinuous(locale: parseLocale()) }
    dispatchMain()
}

Task {
    let locale = parseLocale()
    await ensureMicrophone()
    var backend: Backend?
    if CommandLine.arguments.contains("--record") {
        // The recording is transcribed elsewhere: no speech recogniser, no Speech Recognition permission.
        let rec = RecordBackend()
        do {
            try await rec.start()
            controller.attach(rec)
        } catch {
            fail("Could not start listening: \(error.localizedDescription)")
        }
        return
    }
    if #available(macOS 26.0, *), let a = await AnalyzerBackend.make(locale: locale) {
        backend = a
    }
    if backend == nil { backend = LegacyBackend(locale: locale) }
    do {
        try await backend!.start()
        controller.attach(backend!)
    } catch {
        if backend is AnalyzerBackend {
            // Fall back to the older on-device recogniser before giving up.
            let legacy = LegacyBackend(locale: locale)
            do {
                try await legacy.start()
                controller.attach(legacy)
                return
            } catch {}
        }
        fail("Could not start listening: \(error.localizedDescription)")
    }
}

dispatchMain()
