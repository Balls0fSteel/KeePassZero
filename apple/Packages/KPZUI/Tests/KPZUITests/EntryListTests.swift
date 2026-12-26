// The entry list and the sidebar around it: what is counted, chosen and opened.

import Foundation
import Testing

@testable import KPZUI

@Test(arguments: [
    ("https://example.com/login", "https://example.com/login"),
    ("HTTP://192.0.2.1", "HTTP://192.0.2.1"),
    (" example.com ", "https://example.com"),
    ("example.com:8443/a?b=c", "https://example.com:8443/a?b=c"),
    ("localhost:8080", "https://localhost:8080"),
])
func anAddressOpensInTheBrowser(text: String, opened: String) {
    #expect(webAddress(text)?.absoluteString == opened)
}

@Test(arguments: [
    "", "router", "my example.com", "alex@example.com", "alex:secret@example.com", "mailto:alex@example.com",
    "androidapp://com.example.app", "ftp://example.com", "postgres://db.example.com:5432/app",
    "javascript:alert(1)", "javascript:location.href", "file:///etc/hosts", "/example.com", ".", "example..com", "tel:5550100",
])
func otherAddressesStayText(text: String) {
    #expect(webAddress(text) == nil)
}

@Test(arguments: [
    ("https://www.example.com/", "example.com"), ("http://192.0.2.1", "192.0.2.1"),
    ("example.com/login", "example.com/login"), ("", ""),
])
func aListShowsAShortAddress(url: String, shown: String) {
    #expect(shortAddress(url) == shown)
}

@MainActor
private func library() -> LibraryModel {
    LibraryModel(
        groups: [GroupNode(id: "root", name: "Root", children: [GroupNode(id: "work", name: "Work", children: nil)])],
        entries: [
            EntryRow(id: "a", title: "Alpha", userName: "z", modified: Date(timeIntervalSince1970: 1), tags: ["Favorite", "work"], groupID: "work"),
            EntryRow(id: "b", title: "Beta", userName: "y", modified: Date(timeIntervalSince1970: 3), tags: ["favourites"], groupID: "work"),
            EntryRow(id: "c", title: "Gamma", userName: "x", modified: Date(timeIntervalSince1970: 2), groupID: "root"),
            EntryRow(id: "d", title: "Gone", groupID: "work", inRecycleBin: true),
        ])
}

@Test @MainActor func theSidebarCountsAndLeavesOutTheFavoriteTag() {
    let model = library()
    #expect(model.tags == ["work"])
    #expect(model.counts.groups == ["work": 2, "root": 1])
    #expect(model.counts.lists[.allEntries] == 3)
    #expect(model.counts.lists[.favorites] == 2)
    #expect(model.counts.lists[.recycleBin] == 1)
    #expect(model.expandedGroups == ["root"])
    #expect(!model.hasNoEntries)
}

@Test @MainActor func aBigTreeOpensItsTopLevelOnly() {
    let inner = (0..<25).map { GroupNode(id: "\($0)", name: "\($0)", children: [GroupNode(id: "\($0)x", name: "x", children: nil)]) }
    let model = LibraryModel(groups: [GroupNode(id: "root", name: "Root", children: inner)])
    #expect(model.expandedGroups == ["root"])
}

@Test @MainActor func theFirstEntryIsSelectedAndANeighbourFollowsADeletedOne() {
    let model = library()
    model.selectFirstIfNone()
    #expect(model.selectedEntryID == "a")
    model.selectedEntryID = "c"
    model.selectFirstIfNone()
    #expect(model.selectedEntryID == "c")
    #expect(model.neighbour(of: "a") == "b")
    #expect(model.neighbour(of: "c") == "b")
    #expect(model.neighbour(of: "d") == nil)
}

@Test @MainActor func aListWithoutHeadersSorts() {
    let model = library()
    let orders = EntryListSort.allCases.map { sort in
        model.sortOrder = sort.comparators
        return model.visibleEntries.map(\.id).joined()
    }
    #expect(orders == ["abc", "cba", "bca"])
}
