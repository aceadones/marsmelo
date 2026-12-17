// Record mode (`--record`): capture the microphone to a 16 kHz mono WAV file and hand the file to the
// app, which sends it to the speech server chosen in Settings (any OpenAI-compatible
// /v1/audio/transcriptions endpoint). Nothing is recognised here, so Speech Recognition permission is
// not needed, only the microphone.
//
// Events (one JSON per line): {"type":"ready"}, {"type":"level","rms":0..1},
//   {"type":"recorded","path":"/tmp/...wav","seconds":3.2}   after "stop"
//   {"type":"final","text":""}                               after "stop" when nothing was heard
// Commands on stdin: "stop" (write the file, emit recorded, exit), "cancel" (exit quietly).

import AVFoundation
import Foundation

final class RecordBackend: Backend, @unchecked Sendable {
    let mic = Mic()
    let lock = NSLock()
    var samples: [Int16] = []
    var converter: AVAudioConverter?
    let target = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16_000, channels: 1, interleaved: false)!
    /// Ten minutes at 16 kHz: more than any spoken request, and it keeps memory bounded.
    let maxSamples = 16_000 * 600

    func start() async throws {
        try mic.start { [weak self] buf in self?.feed(buf) }
        converter = AVAudioConverter(from: mic.inputFormat, to: target)
        emit(["type": "ready"])
    }

    func feed(_ buf: AVAudioPCMBuffer) {
        guard let converter else { return }
        let ratio = target.sampleRate / buf.format.sampleRate
        let cap = AVAudioFrameCount(Double(buf.frameLength) * ratio) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: cap) else { return }
        var consumed = false
        var err: NSError?
        converter.convert(to: out, error: &err) { _, status in
            if consumed { status.pointee = .noDataNow; return nil }
            consumed = true
            status.pointee = .haveData
            return buf
        }
        guard err == nil, out.frameLength > 0, let ch = out.floatChannelData else { return }
        let n = Int(out.frameLength)
        lock.lock()
        if samples.count < maxSamples {
            samples.reserveCapacity(samples.count + n)
            for i in 0..<n { samples.append(Int16(max(-1, min(1, ch[0][i])) * 32767)) }
        }
        lock.unlock()
    }

    func finish() async {
        mic.stop()
        let s = lock.withLock { samples }
        // Under a third of a second is a click, not speech.
        guard s.count >= 5_000 else {
            emit(["type": "final", "text": ""])
            return
        }
        let path = NSTemporaryDirectory() + "marsmelo-speech-\(UUID().uuidString).wav"
        guard (try? wav(s).write(to: URL(fileURLWithPath: path), options: .atomic)) != nil else {
            emit(["type": "error", "message": "Could not save the recording."])
            return
        }
        emit(["type": "recorded", "path": path, "seconds": (Double(s.count) / 16_000 * 10).rounded() / 10])
    }

    func cancel() { mic.stop() }

    /// 44-byte header + 16-bit mono PCM.
    func wav(_ s: [Int16]) -> Data {
        var d = Data()
        func u32(_ v: UInt32) { var x = v.littleEndian; d.append(Data(bytes: &x, count: 4)) }
        func u16(_ v: UInt16) { var x = v.littleEndian; d.append(Data(bytes: &x, count: 2)) }
        let dataLen = UInt32(s.count * 2)
        d.append("RIFF".data(using: .ascii)!); u32(36 + dataLen)
        d.append("WAVEfmt ".data(using: .ascii)!); u32(16); u16(1); u16(1); u32(16_000); u32(32_000); u16(2); u16(16)
        d.append("data".data(using: .ascii)!); u32(dataLen)
        s.withUnsafeBufferPointer { p in
            d.append(UnsafeBufferPointer(start: UnsafeRawPointer(p.baseAddress!).assumingMemoryBound(to: UInt8.self), count: s.count * 2))
        }
        return d
    }
}
