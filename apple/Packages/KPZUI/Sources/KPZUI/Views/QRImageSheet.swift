#if os(macOS)
    import AppKit
    import AuthenticationServices
    import SwiftUI
    import UniformTypeIdentifiers

    /// The entry editor receives a checked draft. From the Entry menu, continue
    /// into the same account chooser used for a setup link from Safari.
    struct QRImageSheet: View {
        var replacing = false
        let onSetup: (CodeSetupRequest) -> Void
        @Environment(\.dismiss) private var dismiss
        @State private var choosing = false
        @State private var reading: Task<Void, Never>?
        @State private var problem: QRImage.Problem?
        @State private var phone: CGImage?
        @State private var showing = false
        @State private var replacement: CodeSetupRequest?

        var body: some View {
            VStack(alignment: .leading, spacing: 16) {
                if let replacement {
                    Label(L("Replace One-Time Code?"), systemImage: "arrow.triangle.2.circlepath")
                        .font(.headline)
                    if let name = replacement.name {
                        Text(verbatim: name).lineLimit(2)
                    }
                    Text(L("This will replace the setup key in the editor. Save the entry to keep the change."))
                    Button(L("Replace in Editor")) { onSetup(replacement) }
                } else if let phone {
                    QRPhoneView(phone: phone, showing: $showing)
                } else {
                    Label(L("Read QR Code"), systemImage: "qrcode.viewfinder")
                        .font(.headline)
                    Text(L("Use a screenshot of a passkey request or an authenticator setup code. KeePassZero reads it on this Mac and discards the image."))
                    HStack {
                        Button(L("Choose Image…")) { choosing = true }
                        Button(L("Paste Screenshot")) { paste() }
                        if reading != nil { ProgressView().controlSize(.small) }
                    }
                    .disabled(reading != nil)
                    Text(L("Press Control-Shift-Command-4 and drag around the code to copy a screenshot."))
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    if let problem {
                        Label(message(problem), systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.red)
                    }
                }
                HStack {
                    Spacer()
                    Button(phone == nil ? L("Cancel") : L("Close")) { dismiss() }
                        .keyboardShortcut(.cancelAction)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            .padding(24)
            .frame(width: 448)
            .fileImporter(isPresented: $choosing, allowedContentTypes: [.png, .jpeg, .heic, .tiff, .bmp]) { result in
                switch result {
                case .success(let url): read(.file(url))
                case .failure: problem = .image
                }
            }
            .onDisappear { reading?.cancel() }
            .task(id: phone != nil) {
                guard phone != nil else { return }
                try? await Task.sleep(for: .seconds(90))
                if !Task.isCancelled { dismiss() }
            }
        }

        private func paste() {
            let board = NSPasteboard.general
            guard let type = board.availableType(from: [.png, .tiff]), let data = board.data(forType: type)
            else { problem = .clipboard; return }
            read(.pasted(data))
        }

        private func read(_ input: QRImage.Input) {
            problem = nil
            reading = Task {
                defer { reading = nil }
                do {
                    let result = try await QRImage.read(input)
                    guard !Task.isCancelled else { return }
                    switch result {
                    case .phone(let image): phone = image
                    case .setup(let request):
                        if replacing { replacement = request } else { onSetup(request) }
                    }
                } catch {
                    problem = error as? QRImage.Problem ?? .image
                }
            }
        }

        private func message(_ problem: QRImage.Problem) -> LocalizedStringResource {
            switch problem {
            case .clipboard: L("Copy a screenshot to the clipboard first, or choose an image file.")
            case .image: L("Could not read the image. Try a PNG or JPEG screenshot.")
            case .large: L("The image is too large. Crop it to the QR code and try again.")
            case .missing: L("No readable QR code found. Include the whole code and its white border.")
            case .multiple: L("More than one QR code found. Crop the screenshot to just one code.")
            case .unrelated: L("Choose a passkey QR code or an authenticator setup QR code.")
            case .unsupported: L("KeePassZero makes time-based codes, one per link. It does not support this one.")
            }
        }
    }

    struct AutoFillSettingsButton: View {
        @State private var settingsFailed = false

        var body: some View {
            Button(L("AutoFill Settings…")) {
                Task {
                    do { try await ASSettingsHelper.openCredentialProviderAppSettings() }
                    catch { settingsFailed = true }
                }
            }
            if settingsFailed {
                Text(L("Open System Settings → General → AutoFill & Passwords."))
                    .foregroundStyle(.secondary)
            }
        }
    }

    /// Also available from the saved passkey, without needing a screenshot.
    struct PasskeySignInGuide: View {
        var body: some View {
            VStack(alignment: .leading, spacing: 12) {
                Label(L("Sign In with a Passkey"), systemImage: "person.badge.key")
                    .font(.headline)
                Text(L("Start passkey sign-in on the website and choose KeePassZero in AutoFill on this Mac. If the browser asks for a phone, close that prompt and try again."))
                AutoFillSettingsButton()
                Text(L("Using KeePassXC-Browser? Pair it in Settings → Browser & Passkeys. In the extension, choose General → Enable passkeys."))
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Only the request that the user chose to show is scannable.
    struct QRPhoneView: View {
        let phone: CGImage
        @Binding var showing: Bool

        var body: some View {
            VStack(alignment: .leading, spacing: 16) {
                if showing {
                    Label(L("Use a Nearby Phone"), systemImage: "person.badge.key")
                        .font(.headline)
                    Image(decorative: phone, scale: 2)
                        .interpolation(.none)
                        .frame(width: QRImage.phoneSize, height: QRImage.phoneSize)
                        .background(.white)
                        .frame(maxWidth: .infinity)
                    Text(L("Keep the browser prompt open and Bluetooth on. Scan with KeePassZero on your nearby phone. If the prompt closed, request a fresh code in your browser."))
                } else {
                    PasskeySignInGuide()
                    Divider()
                    Text(L("This QR code connects a nearby phone. Only scan a request you started on this computer. Never scan a code someone sent you."))
                        .font(.callout)
                    Button(L("Show QR Code for Phone")) { showing = true }
                }
            }
        }
    }
#endif
