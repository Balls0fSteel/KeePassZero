#if os(macOS)
    import CoreImage.CIFilterBuiltins
    import Foundation
    import ImageIO
    import KPZCore
    import Vision

    /// A screenshot is untrusted. Never open its URL or retain the surrounding image.
    enum QRImage: Sendable {
        case setup(CodeSetupRequest)
        case phone(CGImage)

        static let phoneSize: CGFloat = 300

        enum Problem: Error {
            case clipboard, image, large, missing, multiple, unrelated, unsupported
        }

        enum Input: Sendable {
            case file(URL)
            case pasted(Data)

            fileprivate func bytes() throws -> Data {
                switch self {
                case .pasted(let data):
                    guard data.count <= 96 << 20 else { throw Problem.large }
                    return data
                case .file(let url):
                    guard url.isFileURL else { throw Problem.image }
                    let started = url.startAccessingSecurityScopedResource()
                    defer { if started { url.stopAccessingSecurityScopedResource() } }
                    guard try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
                    else { throw Problem.image }
                    let file = try FileHandle(forReadingFrom: url)
                    defer { try? file.close() }
                    let limit = 32 << 20
                    guard let data = try file.read(upToCount: limit + 1) else { throw Problem.image }
                    guard data.count <= limit else { throw Problem.large }
                    return data
                }
            }
        }

        @concurrent static func read(_ input: Input) async throws -> QRImage {
            let data = try input.bytes()
            guard let source = CGImageSourceCreateWithData(data as CFData, nil),
                let info = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
                let w = info[kCGImagePropertyPixelWidth] as? Int,
                let h = info[kCGImagePropertyPixelHeight] as? Int
            else { throw Problem.image }
            guard (1...8192).contains(w), (1...8192).contains(h), w * h <= 24_000_000
            else { throw Problem.large }
            guard let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { throw Problem.image }
            try Task.checkCancellation()
            let request = VNDetectBarcodesRequest()
            request.symbologies = [.qr]
            try VNImageRequestHandler(cgImage: image).perform([request])
            let codes = request.results ?? []
            guard codes.count <= 1 else { throw Problem.multiple }
            guard let text = codes.first?.payloadStringValue else { throw Problem.missing }
            return try classify(text)
        }

        static func classify(_ text: String) throws -> QRImage {
            switch ScannedCode(text) {
            case .codeSetup(let url):
                do {
                    return .setup(try CodeSetupRequest(link: url.absoluteString))
                } catch {
                    throw Problem.unsupported
                }
            case .passkey(let url):
                // Draw only the request, with a quiet zone for the phone's scanner.
                let generator = CIFilter.qrCodeGenerator()
                generator.message = Data(url.absoluteString.utf8)
                guard let code = generator.outputImage else { throw Problem.unsupported }
                let bordered = code.composited(over: CIImage(color: .white))
                    .cropped(to: code.extent.insetBy(dx: -4, dy: -4))
                // Use whole points per module on both 1× and 2× displays.
                let scale = 2 * floor(phoneSize / bordered.extent.width)
                let scaled = bordered.samplingNearest().transformed(by: .init(scaleX: scale, y: scale))
                guard let picture = CIContext().createCGImage(scaled, from: scaled.extent)
                else { throw Problem.image }
                return .phone(picture)
            case nil:
                throw Problem.unrelated
            }
        }
    }
#endif
