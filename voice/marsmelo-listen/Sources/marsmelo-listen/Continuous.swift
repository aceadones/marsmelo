// Call mode: continuous on-device recognition with seamless restarts. See the protocol in main.swift.

import AVFoundation
import Foundation
import Speech

final class ContinuousListener: @unchecked Sendable {
    let locale: Locale
    let mic = Mic()
    var recognizer: SFSpeechRecognizer!
    var request: SFSpeechAudioBufferRecognitionRequest?
    var task: SFSpeechRecognitionTask?
    let lock = NSLock()
    var gen = 0
    var muted = false
    var lastText = ""
    var segmentStart = Date()
    var lastChange = Date()
    var quickFailures = 0
    /// SFSpeechRecognizer tasks time out after about a minute: roll over before that, at a pause if possible.
    let rolloverSoft: TimeInterval = 40
    let rolloverHard: TimeInterval = 55

    init(locale: Locale) { self.locale = locale }

    func start() async {
        emit(["type": "state", "state": "starting"])
        await ensureMicrophone()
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
            fail("Speech recognition does not support the language \(locale.identifier).", code: "speech_unavailable")
        }
        guard r.supportsOnDeviceRecognition else {
            fail("On-device speech recognition is not available for \(locale.identifier). Marsmelo never sends audio off this Mac.", code: "speech_no_ondevice")
        }
        recognizer = r
        do {
            try mic.start { [weak self] buf in
                guard let self else { return }
                self.lock.lock()
                let req = self.muted ? nil : self.request
                self.lock.unlock()
                req?.append(buf)
            }
        } catch {
            fail("Could not open the microphone: \(error.localizedDescription)", code: "no_input")
        }
        extraCommandHandler = { [weak self] cmd in self?.handle(cmd) }
        beginSegment()
        emit(["type": "state", "state": "listening"])
        let t = Thread { [weak self] in
            while true {
                Thread.sleep(forTimeInterval: 0.25)
                self?.watchdog()
            }
        }
        t.start()
    }

    /// Start a fresh recognition request. Audio keeps flowing into it at once.
    func beginSegment() {
        lock.lock()
        gen += 1
        let g = gen
        lastText = ""
        segmentStart = Date()
        lastChange = Date()
        let req = SFSpeechAudioBufferRecognitionRequest()
        req.requiresOnDeviceRecognition = true
        req.shouldReportPartialResults = true
        req.taskHint = .dictation
        request = req
        lock.unlock()
        let started = Date()
        task = recognizer.recognitionTask(with: req) { [weak self] result, error in
            self?.onResult(g, started, result, error)
        }
    }

    func onResult(_ g: Int, _ started: Date, _ result: SFSpeechRecognitionResult?, _ error: Error?) {
        lock.lock()
        guard g == gen, !muted else { lock.unlock(); return }
        var text = lastText
        var stable = false
        if let result {
            stable = (result.bestTranscription.segments.last?.confidence ?? 0) > 0
            text = result.bestTranscription.formattedString
            if text != lastText { lastChange = Date() }
            lastText = text
        }
        let finished = (result?.isFinal ?? false) || error != nil
        lock.unlock()
        if !finished {
            emit(["type": "partial", "text": text, "stable": stable, "gen": g])
            return
        }
        // The task ended by itself (timeout, "no speech", or an error): keep its words, start over.
        if !text.isEmpty { quickFailures = 0 }
        else if Date().timeIntervalSince(started) < 1.5 { quickFailures += 1 }
        if quickFailures >= 6 {
            emit(["type": "state", "state": "unavailable", "detail": "Speech recognition keeps failing."])
            fail("Speech recognition stopped working. Is another app using the microphone, or is Speech Recognition off in System Settings?", code: "speech_unavailable")
        }
        emit(["type": "segment", "text": text, "gen": g])
        let delay: TimeInterval = quickFailures > 0 ? min(2.0, 0.25 * Double(quickFailures)) : 0
        if delay > 0 { emit(["type": "state", "state": "restarting"]) }
        DispatchQueue.global().asyncAfter(deadline: .now() + delay) { [weak self] in
            guard let self else { return }
            self.lock.lock()
            let stale = self.gen != g || self.muted
            self.lock.unlock()
            if !stale { self.beginSegment() }
        }
    }

    /// Roll the recogniser over before its own time limit, preferably during a pause.
    func watchdog() {
        lock.lock()
        let age = Date().timeIntervalSince(segmentStart)
        let still = Date().timeIntervalSince(lastChange)
        let g = gen
        let text = lastText
        let skip = muted
        lock.unlock()
        if skip { return }
        if age >= rolloverHard || (age >= rolloverSoft && still >= 0.6) {
            lock.lock()
            guard g == gen else { lock.unlock(); return }
            let oldTask = task
            let oldReq = request
            lock.unlock()
            emit(["type": "segment", "text": text, "gen": g])
            oldReq?.endAudio()
            oldTask?.cancel()
            beginSegment()
        }
    }

    func handle(_ cmd: String) {
        switch cmd {
        case "commit":
            lock.lock()
            let old = task
            let oldReq = request
            lock.unlock()
            // Bump the generation first so the old task's last callbacks are ignored.
            lock.lock(); gen += 1; lock.unlock()
            oldReq?.endAudio()
            old?.cancel()
            if !muted { beginSegment() }
        case "mute":
            lock.lock()
            muted = true
            gen += 1
            let old = task
            let oldReq = request
            request = nil
            lock.unlock()
            mic.meter.silent = true
            oldReq?.endAudio()
            old?.cancel()
            emit(["type": "state", "state": "muted"])
        case "unmute":
            lock.lock()
            let was = muted
            muted = false
            lock.unlock()
            mic.meter.silent = false
            if was { beginSegment() }
            emit(["type": "state", "state": "listening"])
        default: break
        }
    }
}

/// Keeps the listener alive for the life of the process (its callbacks hold it weakly).
nonisolated(unsafe) var continuousListener: ContinuousListener?

func runContinuous(locale: Locale) async {
    let l = ContinuousListener(locale: locale)
    continuousListener = l
    await l.start()
}
