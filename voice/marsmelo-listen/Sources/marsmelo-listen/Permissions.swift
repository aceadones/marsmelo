import AVFoundation
import Foundation
import Speech

func micState() -> String {
    switch AVCaptureDevice.authorizationStatus(for: .audio) {
    case .authorized: return "authorized"
    case .denied: return "denied"
    case .restricted: return "restricted"
    case .notDetermined: return "notDetermined"
    @unknown default: return "denied"
    }
}

func speechState() -> String {
    switch SFSpeechRecognizer.authorizationStatus() {
    case .authorized: return "authorized"
    case .denied: return "denied"
    case .restricted: return "restricted"
    case .notDetermined: return "notDetermined"
    @unknown default: return "denied"
    }
}

/// Print the precise permission state. With `request`, first trigger the system prompts for
/// anything still undecided (this is what makes Marsmelo appear in the Privacy lists).
func reportPermissions(request: Bool) async {
    if request {
        if micState() == "notDetermined" {
            _ = await AVCaptureDevice.requestAccess(for: .audio)
        }
        if speechState() == "notDetermined" {
            _ = await withCheckedContinuation { (c: CheckedContinuation<Bool, Never>) in
                SFSpeechRecognizer.requestAuthorization { c.resume(returning: $0 == .authorized) }
            }
        }
    }
    emit(["type": "permissions", "mic": micState(), "speech": speechState()])
}
