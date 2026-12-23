// Headless snapshots of the entry editor, the history view and the entry pane in light and
// dark, written to $KPZ_SNAPSHOT_DIR (never into the repository). Demo data only.

import Foundation
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
private func snapEditor(_ view: some View, _ name: String, size: CGSize = CGSize(width: 700, height: 900)) throws {
    for (scheme, suffix) in [(ColorScheme.light, "light"), (.dark, "dark")] {
        let url = try Snapshot.write(
            view, name: "\(name)-\(suffix)", size: size, colorScheme: scheme, mode: .hostingView)
        #expect(FileManager.default.fileExists(atPath: url.path))
    }
}

@MainActor
private func demoEditor() -> EntryEditorModel {
    let model = EntryEditorModel(
        entryID: "e2",
        draft: EntryDraft(
            title: "Demo Bank", userName: "demo-user", password: "O0l1I-Il1O0-demo",
            url: "https://bank.example.test", notes: "Demo notes.\nSecond line.",
            tagsText: "finance, important", expires: Date(unixSeconds: 1_800_000_000),
            iconID: 37,
            fields: [
                CustomFieldDraft(name: "Account", value: "DEMO-0001", isProtected: false),
                CustomFieldDraft(name: "PIN", value: "0000", isProtected: true),
            ],
            attachments: [AttachmentDraft(name: "demo-statement.pdf", size: 48_213)]))
    // One invalid field, to show its message.
    let bad = model.addField()
    model.setName("Password", of: bad)
    return model
}

@MainActor
@Test func entryEditorSnapshots() throws {
    try snapEditor(EntryEditorView(model: demoEditor()), "EntryEditor")
    try snapEditor(
        EntryEditorView(model: demoEditor()), "EntryEditor-window",
        size: CGSize(width: 540, height: 600))
    try snapEditor(
        EntryEditorView(model: demoEditor()), "EntryEditor-small",
        size: CGSize(width: 440, height: 340))
}

@MainActor
@Test func oneTimeCodeAndPasskeySnapshots() throws {
    var code = OneTimeCodeDraft()
    code.enter("otpauth://totp/Demo:demo?secret=JBSWY3DPEHPK3PXP&issuer=Demo")
    let passkey = PasskeySummary(site: "bank.example.test", userName: "demo-user")
    let size = CGSize(width: 540, height: 1100)
    let set = EntryEditorModel(entryID: "e2", draft: EntryDraft(title: "Demo Bank", code: code, passkey: passkey))
    try snapEditor(EntryEditorView(model: set), "EntryEditor-code", size: size)
    set.enterOneTimeCode("123456")
    set.draft.passkey = nil
    try snapEditor(EntryEditorView(model: set), "EntryEditor-code-wrong", size: size)
    let removed = EntryEditorModel(entryID: "e2", draft: EntryDraft(title: "Demo Bank", code: .unreadable))
    try snapEditor(EntryEditorView(model: removed), "EntryEditor-code-unreadable", size: size)
    removed.draft.code = nil
    try snapEditor(EntryEditorView(model: removed), "EntryEditor-code-removed", size: size)
    let detail = EntryDetailModel(
        entryID: "e2", title: "Demo Bank",
        fields: [FieldRow(id: "UserName", label: "User Name", value: "demo-user", isConcealed: false)],
        passkey: passkey)
    try snapEditor(EntryDetailView(detail: detail), "Detail-passkey", size: CGSize(width: 420, height: 300))
}

@MainActor
@Test func historySnapshots() throws {
    let day = Date(unixSeconds: 1_765_000_000)
    let fields: [UInt32: [FieldRow]] = [
        1: [
            FieldRow(id: "UserName", label: "User Name", value: "demo-user", isConcealed: false),
            FieldRow(id: "Password", label: "Password", value: nil, isConcealed: true),
            FieldRow(id: "URL", label: "URL", value: "https://bank.example.test", isConcealed: false),
        ]
    ]
    let model = EntryHistoryModel(
        entryID: "e2",
        versions: [
            HistoryRow(id: 1, modified: day, title: "Demo Bank"),
            HistoryRow(id: 0, modified: day.addingTimeInterval(-86_400 * 30), title: "Demo Bank (old)"),
        ],
        fields: fields)
    try snapEditor(HistoryView(model: model), "History", size: CGSize(width: 720, height: 460))
    try snapEditor(
        HistoryView(model: EntryHistoryModel(entryID: "e2", versions: [])), "History-empty",
        size: CGSize(width: 720, height: 460))
}

@MainActor
@Test func entryPaneShowsTheDetailWithoutAnEditor() throws {
    let library = LibraryModel(entries: [EntryRow(id: "e1", title: "Demo Mail")])
    try snapEditor(EntryPane(library: library, editor: nil), "EntryPane-no-selection")
}
