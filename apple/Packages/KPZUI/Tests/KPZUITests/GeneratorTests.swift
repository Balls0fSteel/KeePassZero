// The generator model draws from the core and follows its settings.

import Foundation
import KPZCore
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
@Test func generatorFollowsItsSettings() throws {
    let model = GeneratorModel()
    #expect(model.password.count == 20)
    model.length = 32
    #expect(model.password.count == 32)
    model.upper = false
    model.symbols = false
    model.digits = false
    #expect(model.passwordText.allSatisfy { $0.isLowercase })
    model.lower = false
    #expect(model.settingsInvalid)
    #expect(model.password.isEmpty)
    model.digits = true
    #expect(!model.settingsInvalid)
    #expect(model.passwordText.allSatisfy { $0.isNumber })
    #expect(model.entropyBits > 100)
}

@MainActor
@Test func generatorMakesPassphrases() throws {
    let model = GeneratorModel()
    model.mode = .passphrase
    model.words = 5
    model.separator = "."
    #expect(model.passwordText.split(separator: ".").count == 5)
    #expect(model.strength != nil)
    let first = model.password
    model.regenerate()
    #expect(model.password != first)
}

@MainActor
@Test func generatorSnapshots() throws {
    let model = GeneratorModel()
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        _ = try Snapshot.write(
            GeneratorView(model: model, use: { _ in }), name: "Generator-\(suffix)",
            size: CGSize(width: 440, height: 560), colorScheme: scheme, mode: .hostingView)
    }
}
