// The record identifier KeePassZero gives each credential identity it hands to the
// system's identity store (M6): which database and which entry, so the AutoFill extension
// can find the entry again when the system offers that identity. Holds two ids only: no
// title, user name, URL or path.

import Foundation

public struct CredentialRecordID: Hashable, Sendable {
    /// `RecentDatabase.id` of the database.
    public var database: UUID
    /// The entry's id as the core gives it (`EntryRecord.id`).
    public var entry: String

    public init(database: UUID, entry: String) {
        self.database = database
        self.entry = entry
    }

    /// `<database uuid>/<entry id>`.
    public var string: String { database.uuidString + "/" + entry }

    /// Parses `string`; nil for anything else.
    public init?(_ string: String) {
        let parts = string.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false)
        guard parts.count == 2, let database = UUID(uuidString: String(parts[0])),
            !parts[1].isEmpty
        else { return nil }
        self.init(database: database, entry: String(parts[1]))
    }
}
