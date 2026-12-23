import AVFoundation
import KPZUI
import SwiftUI
import VisionKit

/// Reads the QR code another device shows to save or use a passkey on this phone, or a
/// one-time-code setup code. The picture never leaves the camera view.
struct PhoneScanner: View {
    enum Purpose: Equatable {
        /// Passkeys are offered at sign-in only when the app may tell iOS about them.
        case anyCode(suggestionsOn: Bool)
        /// For the entry being edited: a passkey code has no place there.
        case oneTimeCode
    }

    let purpose: Purpose
    let onCode: (ScannedCode) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var unknown = false
    @State private var asked = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if asked, DataScannerViewController.isSupported, DataScannerViewController.isAvailable {
                    CodeCamera { text in
                        if let code = accepted(text) { onCode(code) } else { unknown = true }
                    }
                    .ignoresSafeArea(edges: .horizontal)
                    .accessibilityLabel("Camera")
                } else if !asked {
                    Color.black
                } else {
                    ContentUnavailableView {
                        Label("Camera Not Available", systemImage: "camera")
                    } description: {
                        Text("Allow KeePassZero to use the camera in Settings. You can also scan the code with the iPhone’s Camera app and choose KeePassZero there.")
                    } actions: {
                        if let url = URL(string: UIApplication.openSettingsURLString) {
                            Link("Open Settings", destination: url)
                        }
                    }
                }
                VStack(alignment: .leading, spacing: 8) {
                    if unknown {
                        Label(purpose == .oneTimeCode ? "This is not a one-time code QR code."
                              : "This is not a passkey or one-time code QR code.",
                              systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.red)
                    }
                    if purpose == .oneTimeCode {
                        Text("Scan the QR code the site shows when you turn on two-factor sign-in.")
                    } else {
                        Text("On the other device, choose to use a phone or tablet for the passkey, then scan its code. iOS asks where to keep the passkey: choose KeePassZero.")
                    }
                    if purpose == .anyCode(suggestionsOn: false) {
                        Text("To be offered your passkeys when you sign in, turn on Suggest matching logins in Settings.")
                    }
                }
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
            }
            .navigationTitle("Scan QR Code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } } }
        }
        .task {
            // The first use asks for the camera; the view then shows it.
            _ = await AVCaptureDevice.requestAccess(for: .video)
            asked = true
        }
    }
}

extension PhoneScanner {
    private func accepted(_ text: String) -> ScannedCode? {
        let code = ScannedCode(text)
        if purpose == .oneTimeCode, case .passkey = code { return nil }
        return code
    }
}

private struct CodeCamera: UIViewControllerRepresentable {
    let onText: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])], isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        return scanner
    }

    func updateUIViewController(_ scanner: DataScannerViewController, context: Context) {
        context.coordinator.onText = onText
        if !scanner.isScanning { try? scanner.startScanning() }
    }

    static func dismantleUIViewController(_ scanner: DataScannerViewController, coordinator: Coordinator) {
        scanner.stopScanning()
    }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        var onText: (String) -> Void = { _ in }
        private var last: String?

        func dataScanner(_ dataScanner: DataScannerViewController, didAdd addedItems: [RecognizedItem],
                         allItems: [RecognizedItem]) {
            for case .barcode(let code) in addedItems {
                guard let text = code.payloadStringValue, text != last else { continue }
                last = text
                onText(text)
                return
            }
        }
    }
}
