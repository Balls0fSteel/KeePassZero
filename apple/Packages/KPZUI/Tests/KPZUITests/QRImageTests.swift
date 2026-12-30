#if os(macOS)
    import CoreImage.CIFilterBuiltins
    import Foundation
    import SwiftUI
    import Testing
    import Vision

    @testable import KPZUI

    @Suite struct QRImageTests {
        private func png(_ message: String, twice: Bool = false, inverted: Bool = false) throws -> Data {
            let generator = CIFilter.qrCodeGenerator()
            generator.message = Data(message.utf8)
            let qr = try #require(generator.outputImage).transformed(by: .init(scaleX: 8, y: 8))
            let white = CIImage(color: .white)
            var screen = qr.composited(over: white)
            if twice {
                screen = qr.transformed(by: .init(translationX: 550, y: 0)).composited(over: screen)
            }
            if inverted { screen = screen.applyingFilter("CIColorInvert") }
            return try #require(CIContext().pngRepresentation(
                of: screen.cropped(to: CGRect(x: -60, y: -60, width: 1200, height: 620)),
                format: .RGBA8, colorSpace: CGColorSpaceCreateDeviceRGB()))
        }

        @Test func screenshotSetup() async throws {
            let text = "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP&issuer=Example&digits=8"
            let data = try png(text)
            guard case .setup(let request) = try await QRImage.read(.pasted(data)) else {
                Issue.record("Expected an authenticator setup")
                return
            }
            #expect(request.issuer == "Example")
            var draft = OneTimeCodeDraft()
            draft.enter(request.uri)
            #expect(draft.problem == nil)
            #expect(draft.style == .digits(8))
            #expect(draft.code(at: .now) != nil)
            let two = try png(text, twice: true)
            await #expect(throws: QRImage.Problem.multiple) { _ = try await QRImage.read(.pasted(two)) }
        }

        @MainActor @Test func nearbyRequestRedrawsForPhone() async throws {
            let text = "FIDO:/" + String(repeating: "1234567890", count: 16)
            let data = try png(text)
            let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".png")
            defer { try? FileManager.default.removeItem(at: url) }
            try data.write(to: url)
            guard case .phone(let image) = try await QRImage.read(.file(url)) else {
                Issue.record("Expected a nearby-device request")
                return
            }
            #expect(image.width == image.height)
            #expect(image.width <= Int(QRImage.phoneSize * 2))
            for showing in [false, true] {
                let picture = try Snapshot.write(
                    QRPhoneView(phone: image, showing: .constant(showing)).padding(24),
                    name: showing ? "qr-phone" : "qr-confirm",
                    size: CGSize(width: 448, height: showing ? 480 : 240),
                    colorScheme: .dark, mode: .hostingView)
                let request = VNDetectBarcodesRequest()
                request.symbologies = [.qr]
                try VNImageRequestHandler(url: picture).perform([request])
                if showing {
                    #expect(request.results?.first?.payloadStringValue == text)
                } else {
                    #expect(request.results?.isEmpty == true)
                }
            }
        }

        @Test func lightCodeOnDarkBackground() async throws {
            let text = "FIDO:/" + String(repeating: "1234567890", count: 16)
            let data = try png(text, inverted: true)
            guard case .phone = try await QRImage.read(.pasted(data)) else {
                Issue.record("Expected a nearby-device request")
                return
            }
        }

        @MainActor @Test func screenshotRequiresReviewAndDoesNotConsumeAnotherLink() async throws {
            let t = TestApp()
            let (session, url) = try await openCopy(t)
            defer { session.lock(); removeCopy(url) }
            let library = try #require(session.library)
            let count = library.entriesInUse.count
            let data = try png("otpauth://totp/Demo:sample?secret=JBSWY3DPEHPK3PXP&issuer=Demo")
            guard case .setup(let request) = try await QRImage.read(.pasted(data)) else {
                Issue.record("Expected a setup link")
                return
            }
            let model = CodeSetupModel(app: t.app, request: request, session: session)
            model.choice = .newEntry
            #expect(library.entriesInUse.count == count)
            let other = try #require(URL(string: "otpauth://totp/Other?secret=JBSWY3DPEHPK3PXP"))
            t.app.receiveCodeSetup(other)
            let waiting = try #require(t.app.codeSetup?.id)
            #expect(model.store())
            #expect(t.app.codeSetup?.id == waiting)
            let added = await waitFor { library.entriesInUse.first { $0.title == "Demo" && $0.hasOneTimeCode } }
            #expect(added != nil)
        }

        @MainActor @Test func screenshotPickerLayout() throws {
            try Snapshot.write(QRImageSheet { _ in }, name: "qr-image",
                               size: CGSize(width: 448, height: 254), mode: .hostingView)
        }

        @Test func refusesUnrelatedAndInvalidContent() async throws {
            for text in ["https://example.org", "FIDO:/12", "JBSWY3DPEHPK3PXP"] {
                #expect(throws: QRImage.Problem.unrelated) { _ = try QRImage.classify(text) }
            }
            #expect(throws: QRImage.Problem.unsupported) { _ = try QRImage.classify("otpauth://totp/no-key") }
            await #expect(throws: QRImage.Problem.image) { _ = try await QRImage.read(.pasted(Data())) }
        }
    }
#endif
