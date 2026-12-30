// What a QR code from the phone's scanner or a desktop screenshot is for.

import Foundation

public enum ScannedCode: Equatable, Sendable {
    /// "Use a phone or tablet" on another device (FIDO cross-device sign-in): the system
    /// takes the link, asks where to keep the passkey, and talks to the other device.
    case passkey(URL)
    /// A one-time-code setup link.
    case codeSetup(URL)

    /// Nil for any other content. Only the two exact forms get through: a code is untrusted
    /// input, and a link from it must not reach another app.
    public init?(_ text: String) {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let prefix = "FIDO:/"
        if text.prefix(prefix.count).uppercased() == prefix {
            let digits = text.dropFirst(prefix.count)
            guard (20...2000).contains(digits.count),
                digits.utf8.allSatisfy({ (0x30...0x39).contains($0) }),
                let url = URL(string: prefix + digits)
            else { return nil }
            self = .passkey(url)
        } else if let url = URL(string: text), url.scheme?.lowercased() == AppModel.codeSetupScheme {
            self = .codeSetup(url)
        } else {
            return nil
        }
    }
}
