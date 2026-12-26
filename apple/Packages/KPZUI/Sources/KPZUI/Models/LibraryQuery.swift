// Turning core snapshots into sidebar and table rows, and choosing the rows for a sidebar
// item. All filtering the FFI does not do yet lives here, so it can move to the core
// (group and smart-list options) in one place.

import Foundation
import KPZCore

/// Everything the library shows, read from the vault in one go (off the main actor).
struct LibrarySnapshot: Sendable {
    var groups: [GroupNode]
    var rows: [EntryRow]
    var recycleBinID: String?

    /// Reads groups and every entry (recycle bin included). Stops with `VaultError.Cancelled` once `cancel` is
    /// cancelled or the vault is locked.
    static func load(from vault: Vault, cancel: CancelToken? = nil) throws -> LibrarySnapshot {
        let info = try vault.info()
        let groupInfos = try vault.groups()
        let summaries = try vault.entries(
            query: "", options: SearchOptions(includeRecycleBin: true))
        var groupNames: [String: String] = [:]
        for group in groupInfos { groupNames[group.id] = group.name }
        var rows: [EntryRow] = []
        rows.reserveCapacity(summaries.count)
        for summary in summaries {
            if cancel?.isCancelled() == true || vault.isLocked() { throw VaultError.Cancelled }
            rows.append(EntryRow(summary: summary, groupName: groupNames[summary.groupId] ?? ""))
        }
        return LibrarySnapshot(
            groups: groupTree(groupInfos, rootID: info.rootGroupId),
            rows: rows, recycleBinID: info.recycleBinId)
    }
}

/// Field names that hold one-time-code settings in the conventions KeePass apps use.
func hasOneTimeCodeField(_ names: [String]) -> Bool {
    names.contains { name in
        name == "otp" || name == "TOTP Seed" || name.hasPrefix("TimeOtp-Secret")
            || name.hasPrefix("HmacOtp-Secret")
    }
}

/// The sidebar tree: the root group with its sub-groups, leaving out the recycle bin and
/// everything in it (the Recycle Bin smart list shows those).
func groupTree(_ groups: [GroupInfo], rootID: String) -> [GroupNode] {
    let visible = groups.filter { !$0.isRecycleBin && !$0.inRecycleBin }
    var children: [String: [GroupInfo]] = [:]
    for group in visible {
        if let parent = group.parentId { children[parent, default: []].append(group) }
    }
    func node(_ group: GroupInfo) -> GroupNode {
        let kids = (children[group.id] ?? []).map(node)
        return GroupNode(id: group.id, name: group.name, children: kids.isEmpty ? nil : kids)
    }
    guard let root = visible.first(where: { $0.id == rootID }) ?? visible.first else {
        return []
    }
    return [node(root)]
}

extension EntryRow {
    init(summary: EntrySummary, groupName: String) {
        self.init(
            id: summary.id, title: summary.title ?? "", userName: summary.userName ?? "",
            url: summary.url ?? "", modified: summary.modified.map(Date.init(unixSeconds:)),
            expires: summary.expiresAt.map(Date.init(unixSeconds:)), tags: summary.tags,
            hasOneTimeCode: summary.hasOtp, hasPasskey: summary.hasPasskey, groupID: summary.groupId, groupName: groupName,
            inRecycleBin: summary.inRecycleBin, iconID: Int(summary.iconId ?? 0),
            customIconID: summary.customIconId)
    }
}

/// How many entries each group and smart list shows, counted in one pass.
struct LibraryCounts: Equatable {
    var groups: [String: Int] = [:]
    var lists: [SmartList: Int] = [:]

    init() {}

    init(_ rows: [EntryRow], now: Date) {
        let limit = now.addingTimeInterval(LibraryFilter.expiringWindow)
        for row in rows {
            guard !row.inRecycleBin else {
                lists[.recycleBin, default: 0] += 1
                continue
            }
            groups[row.groupID, default: 0] += 1
            lists[.allEntries, default: 0] += 1
            if row.isFavorite { lists[.favorites, default: 0] += 1 }
            if row.hasOneTimeCode { lists[.oneTimeCodes, default: 0] += 1 }
            if row.hasPasskey { lists[.passkeys, default: 0] += 1 }
            if let expires = row.expires, expires <= limit { lists[.expiring, default: 0] += 1 }
        }
    }
}

/// How a list without column headers is sorted.
public enum EntryListSort: String, CaseIterable, Sendable {
    case title, userName, modified

    public var comparators: [KeyPathComparator<EntryRow>] {
        switch self {
        case .title: [KeyPathComparator(\.title)]
        case .userName: [KeyPathComparator(\.userName), KeyPathComparator(\.title)]
        case .modified: [KeyPathComparator(\.modified, order: .reverse), KeyPathComparator(\.title)]
        }
    }

    public var title: LocalizedStringResource {
        switch self {
        case .title: L("Title")
        case .userName: L("User Name")
        case .modified: L("Last Changed")
        }
    }
}

/// Row selection rules.
enum LibraryFilter {
    /// Entries that expire within this time, or have expired, are in "Expiring".
    static let expiringWindow: TimeInterval = 30 * 86_400

    /// The rows for a sidebar item (no search).
    static func rows(_ all: [EntryRow], for item: SidebarItem?, now: Date) -> [EntryRow] {
        switch item {
        case nil, .smart(.allEntries):
            return all.filter { !$0.inRecycleBin }
        case .smart(.favorites):
            return all.filter { !$0.inRecycleBin && $0.isFavorite }
        case .smart(.oneTimeCodes):
            return all.filter { !$0.inRecycleBin && $0.hasOneTimeCode }
        case .smart(.passkeys):
            return all.filter { !$0.inRecycleBin && $0.hasPasskey }
        case .smart(.expiring):
            let limit = now.addingTimeInterval(expiringWindow)
            return all.filter { row in
                guard !row.inRecycleBin, let expires = row.expires else { return false }
                return expires <= limit
            }
        case .smart(.recycleBin):
            return all.filter(\.inRecycleBin)
        case .group(let id):
            return all.filter { $0.groupID == id && !$0.inRecycleBin }
        case .tag(let tag):
            return all.filter { !$0.inRecycleBin && $0.tags.contains(tag) }
        }
    }

    /// The rows a search looks through: the whole database (UX.md, Search), or the recycle
    /// bin while it is selected.
    static func searchScope(_ all: [EntryRow], for item: SidebarItem?) -> [EntryRow] {
        item == .smart(.recycleBin) ? all.filter(\.inRecycleBin) : all.filter { !$0.inRecycleBin }
    }

    /// Search over the row snapshots alone (libraries without a vault: previews, tests).
    static func localMatches(_ rows: [EntryRow], query: String) -> Set<String> {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        return Set(
            rows.filter { row in
                let haystack = ([row.title, row.userName, row.url] + row.tags)
                return words.allSatisfy { word in
                    haystack.contains { $0.localizedStandardContains(word) }
                }
            }.map(\.id))
    }

    /// Tags of entries outside the recycle bin with how many entries carry each.
    static func tagCounts(_ all: [EntryRow]) -> [String: Int] {
        var counts: [String: Int] = [:]
        for row in all where !row.inRecycleBin {
            for tag in Set(row.tags) { counts[tag, default: 0] += 1 }
        }
        return counts
    }
}
