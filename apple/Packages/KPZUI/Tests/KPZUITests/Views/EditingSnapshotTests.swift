// Headless snapshots of the M5 database sheets and the save banners, light and dark,
// written to $KPZ_SNAPSHOT_DIR (never into the repository). Demo data only.

import Foundation
import KPZCore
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
@Test func databaseSettingsSheetSnapshots() throws {
    let settings = DatabaseSettings(
        name: "Demo Database", description: "Demo description", defaultUserName: "demo-user",
        recycleBinEnabled: true, historyMaxItems: 10, historyMaxSize: 6 << 20, color: "")
    let argon = DatabaseSettingsModel(
        settings: settings, kdf: .argon2id(memory: 64 << 20, iterations: 2, parallelism: 2),
        cipher: .chaCha20)
    try snap(DatabaseSettingsView(model: argon), "DatabaseSettings", size: CGSize(width: 520, height: 900))
    let aes = DatabaseSettingsModel(settings: settings, kdf: .aesKdf(rounds: 2_000_000), cipher: .aes256)
    aes.limitHistorySize = false
    try snap(DatabaseSettingsView(model: aes), "DatabaseSettings-aes", size: CGSize(width: 520, height: 900))
}

@MainActor
@Test func credentialSheetSnapshots() throws {
    let change = ChangeMasterKeyModel(editor: nil)
    change.form.password = "demo-pass"
    change.form.confirmation = "demo-pas"
    change.form.keyFileURL = URL(filePath: "/demo/demo.keyx")
    try snap(ChangeMasterKeyView(model: change), "ChangeMasterKey", size: CGSize(width: 480, height: 440))

    let new = NewDatabaseModel()
    new.name = "Demo Database"
    new.form.password = "correct horse battery staple demo"
    new.form.confirmation = "correct horse battery staple demo"
    try snap(
        NewDatabaseView(model: new, chooseLocation: { _ in nil }, create: { _ in false }),
        "NewDatabase", size: CGSize(width: 480, height: 480))
}

@MainActor
@Test func bannerSnapshots() throws {
    let report = MergeReport(
        entriesAdded: 2, entriesUpdated: 1, entriesMoved: 0, entriesDeleted: 0, groupsAdded: 1,
        groupsUpdated: 0, groupsMoved: 0, groupsDeleted: 0, historyAdded: 1, deletedRecords: 0,
        metaUpdated: false, skippedAmbiguous: 0, changed: true, needsWriteBack: false, revision: 3)
    let failures: [SaveFailure] = [
        .readOnly, .noWriteAccess, .fileMissing, .otherCredentials, .cannotMerge, .writeFailed,
    ]
    let banners = VStack(spacing: 0) {
        KeptChangesBanner(
            date: Date(timeIntervalSince1970: 1_765_000_000), isSaving: false, merge: {},
            discard: {})
        SaveFailureBanner(
            failure: .needsUpgrade, missingHeaderHash: true, isSaving: false, retry: {},
            upgrade: {})
        ForEach(failures, id: \.self) { failure in
            SaveFailureBanner(
                failure: failure, missingHeaderHash: false, isSaving: false, retry: {},
                upgrade: {})
        }
        MergeBanner(report: report, dismiss: {})
        Spacer()
    }
    try snap(banners, "Banners", size: CGSize(width: 720, height: 640))
    #expect(MergeBanner.summary(report).contains("2"))
}
