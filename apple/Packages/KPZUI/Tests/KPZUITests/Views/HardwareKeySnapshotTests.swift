// Headless snapshots of the hardware-key controls (M7) and the weak-KDF warning, light and
// dark, written to $KPZ_SNAPSHOT_DIR (never into the repository). Demo data only.

import Foundation
import KPZCore
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
private func snap(_ view: some View, _ name: String, size: CGSize) throws {
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        let url = try Snapshot.write(
            view, name: "\(name)-\(suffix)", size: size, colorScheme: scheme, mode: .hostingView)
        #expect(FileManager.default.fileExists(atPath: url.path))
    }
}

@MainActor
@Test func unlockWithAHardwareKeySnapshots() async throws {
    let k = KeyApp()
    let session = DatabaseSession(
        id: UUID(), displayName: "Demo Database", fileURL: nil, bookmark: nil, keyFileBookmark: nil,
        services: k.t.app.services)
    let choice = session.unlockForm.hardwareKey
    choice.isOn = true
    try snap(UnlockView(session: session), "Unlock-hwkey-nokey", size: CGSize(width: 500, height: 620))

    k.backend.set([yubiKeyInfo(id: 1, product: "YubiKey 5 NFC")])
    _ = await waitFor { choice.keys.isEmpty ? nil : true }
    session.unlockForm.canQuickUnlock = true  // hidden while the key is on
    try snap(UnlockView(session: session), "Unlock-hwkey-one", size: CGSize(width: 500, height: 620))

    k.backend.set([yubiKeyInfo(id: 1, product: "YubiKey 5 NFC"), yubiKeyInfo(id: 2, product: "YubiKey 5C")])
    _ = await waitFor { choice.keys.count == 2 ? true : nil }
    choice.slot = 1
    session.unlockForm.errorMessage = HardwareKeyProblem.accessDenied.message
    try snap(UnlockView(session: session), "Unlock-hwkey-two-denied", size: CGSize(width: 500, height: 660))

    session.unlockForm.errorMessage = nil
    session.unlockForm.isBusy = true
    session.unlockForm.isWaitingForKey = true
    try snap(UnlockView(session: session), "Unlock-hwkey-touch", size: CGSize(width: 500, height: 620))
    choice.isOn = false
}

@MainActor
@Test func hardwareKeySheetsSnapshots() async throws {
    let k = KeyApp()
    k.backend.set([yubiKeyInfo(id: 1, product: "YubiKey 5 NFC")])
    let new = NewDatabaseModel(hardwareKeys: k.service)
    new.name = "Demo Database"
    new.hardwareKey.isOn = true
    _ = await waitFor { new.hardwareKey.keys.isEmpty ? nil : true }
    try snap(
        NewDatabaseView(model: new, chooseLocation: { _ in nil }, create: { _ in false }),
        "NewDatabase-hwkey", size: CGSize(width: 520, height: 700))
    new.close()

    let change = ChangeMasterKeyModel(editor: nil)
    change.form.password = "demo-pass"
    change.form.confirmation = "demo-pass"
    try snap(ChangeMasterKeyView(model: change), "ChangeMasterKey-hwkey-off", size: CGSize(width: 520, height: 560))
}

@MainActor
@Test func weakKdfWarningSnapshots() throws {
    let settings = DatabaseSettings(
        name: "Demo Database", description: "", defaultUserName: "",
        recycleBinEnabled: true, historyMaxItems: 10, historyMaxSize: 6 << 20, color: "")
    let weak = DatabaseSettingsModel(
        settings: settings, kdf: .argon2id(memory: 8 << 20, iterations: 1, parallelism: 2),
        cipher: .chaCha20)
    #expect(weak.kdfWeakness == .lowMemory)
    try snap(DatabaseSettingsView(model: weak), "DatabaseSettings-weak", size: CGSize(width: 520, height: 960))
    let aes = DatabaseSettingsModel(settings: settings, kdf: .aesKdf(rounds: 5_000), cipher: .aes256)
    #expect(aes.kdfWeakness == .fewRounds)
    try snap(DatabaseSettingsView(model: aes), "DatabaseSettings-weak-aes", size: CGSize(width: 520, height: 960))
}
