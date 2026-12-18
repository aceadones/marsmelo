# MarsMelo v0.1.3

- Mac releases now have a consistent code-signing identity, helping macOS remember privacy permissions across updates. You may need to grant access once again when upgrading from an earlier release.
- Microphone and Speech Recognition requests originate in the MarsMelo application itself. Screen Recording also uses ScreenCaptureKit to help register the application.
- Windows settings clearly identify the current dictation and hands-free call limitations. The Windows PowerShell installer is included in the signed release assets.
- Security improvements to local data resets, approvals, app-link authentication, signed installer verification and diagnostics.

Apple Silicon and Windows x64 builds are provided; Windows remains a preview. The Mac certificate is self-signed and is not an Apple Developer ID certificate. Real-device permission behavior is still being tested.

Update from the app or run `marsmelo update`. To remove the app and all saved local data, run `marsmelo uninstall --purge`.
