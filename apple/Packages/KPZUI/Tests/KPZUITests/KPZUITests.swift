// Wave-0 checks: models construct, the stub flows run, views render headless to PNG.

import Foundation
import ImageIO
import KPZPlatform
import SwiftUI
import Testing

@testable import KPZUI

@MainActor
@Test func appModelOpensLockedSession() {
    let app = AppModel.preview()
    #expect(app.sessions.isEmpty)
    let session = app.open(url: URL(filePath: "/demo/Demo.kdbx"))
    #expect(session.displayName == "Demo")
    #expect(session.state == .locked)
    #expect(app.sessions.count == 1)
    app.lockAll()
    app.close(session)
    #expect(app.sessions.isEmpty)
}

@MainActor
@Test func libraryFromRows() {
    let library = LibraryModel(
        groups: [GroupNode(id: "g1", name: "Email")],
        entries: [EntryRow(id: "e1", title: "Demo mail", userName: "demo")])
    #expect(library.visibleEntries.count == 1)
    #expect(library.selection == .smart(.allEntries))
}

@MainActor
@Test func detailRevealToggles() {
    let detail = EntryDetailModel(
        entryID: "e1", title: "Demo",
        fields: [FieldRow(id: "Password", label: "Password", value: nil, isConcealed: true)])
    detail.reveal("Password")
    #expect(detail.revealed.contains("Password"))
    detail.reveal("Password")
    #expect(detail.revealed.isEmpty)
}

@MainActor
@Test func rootViewSnapshot() throws {
    let url = try Snapshot.write(RootView(app: AppModel.preview()), name: "RootView-welcome")
    let source = try #require(CGImageSourceCreateWithURL(url as CFURL, nil))
    let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
    #expect(image.width == 1600)
    #expect(image.height == 1000)
}

/// AppKit-backed views (split view, list, table) need the hosting mode.
@MainActor
@Test func libraryViewSnapshot() throws {
    let library = LibraryModel(
        groups: [GroupNode(id: "g1", name: "Email")],
        entries: [EntryRow(id: "e1", title: "Demo mail", userName: "demo")])
    let url = try Snapshot.write(
        LibraryView(library: library), name: "LibraryView-stub", mode: .hostingView)
    #expect(FileManager.default.fileExists(atPath: url.path))
}
