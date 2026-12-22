// Which QR codes the phone's scanner acts on.

import Foundation
import Testing

@testable import KPZUI

@Suite struct ScannedCodeTests {
    private let digits = String(repeating: "0123456789", count: 16)

    @Test func passkeyAndSetupCodesAreTold() throws {
        let passkey = try #require(URL(string: "FIDO:/" + digits))
        #expect(ScannedCode("FIDO:/" + digits) == .passkey(passkey))
        #expect(ScannedCode(" fido:/\(digits)\n") == .passkey(passkey))
        let setup = "otpauth://totp/Example:jdoe?secret=JBSWY3DPEHPK3PXP"
        #expect(ScannedCode(setup) == .codeSetup(try #require(URL(string: setup))))
    }

    @Test func nothingElseIsOpened() {
        for text in [
            "", "https://example.com", "FIDO:/", "FIDO:/123", "FIDO://" + digits,
            "FIDO:/" + digits + "/x", "FIDO:/" + digits + "?a=1", "xFIDO:/" + digits,
            "FIDO:/" + String(repeating: "1", count: 3000), "tel:123", "otpauth-migration://offline?data=x",
        ] {
            #expect(ScannedCode(text) == nil, "\(text.prefix(20))")
        }
    }
}
