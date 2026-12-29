// The entry editor (UX.md, Editing): a draft of one entry, edited independently and
// written back as ONE `Command.editEntry` holding only what changed, so a save adds one
// history version. Protected values are revealed into the draft only while the editor is
// open; `discard()` empties every draft string on close and lock.

import Foundation
import KPZCore
import KPZPlatform
import Observation

/// A custom string field in the draft.
public struct CustomFieldDraft: Identifiable, Sendable, Equatable, Hashable {
    public let id: UUID
    public var name: String
    public var value: String
    /// Stored protected in the file (concealed in the detail).
    public var isProtected: Bool
    /// The user set the protect toggle; until then it follows the name (`shouldProtect`).
    var protectionChosen: Bool

    public init(
        id: UUID = UUID(), name: String, value: String, isProtected: Bool,
        protectionChosen: Bool = true
    ) {
        self.id = id
        self.name = name
        self.value = value
        self.isProtected = isProtected
        self.protectionChosen = protectionChosen
    }
}

/// An attachment in the draft. Bytes are held only for files added in this edit.
public struct AttachmentDraft: Identifiable, Sendable, Equatable, Hashable {
    public var id: String { name }
    public var name: String
    /// Bytes, when known.
    public var size: UInt64?
    /// The bytes of a file added in this edit; nil for one already in the entry.
    var data: Data?

    public init(name: String, size: UInt64?, data: Data? = nil) {
        self.name = name
        self.size = size
        self.data = data
    }
}

/// Everything the editor changes, as plain values (compared with the loaded state).
public struct EntryDraft: Sendable, Equatable {
    public var title = ""
    public var userName = ""
    public var password = ""
    public var url = ""
    public var notes = ""
    /// Tags as typed, separated by commas or semicolons.
    public var tagsText = ""
    /// The tag that marks a favorite, as the entry spells it: the star shows and changes it.
    var favoriteTags: [String] = []
    /// Expiry time; nil when the entry does not expire.
    public var expires: Date?
    /// A standard icon, 0 to 68.
    public var iconID: Int = 0
    /// A custom icon of the database; picking a standard icon drops it.
    public var customIconID: String?
    public var fields: [CustomFieldDraft] = []
    public var attachments: [AttachmentDraft] = []
    /// The one-time code; nil for none.
    public var code: OneTimeCodeDraft?
    /// The passkey; nil for none. It can be removed here, not changed.
    public var passkey: PasskeySummary?

    public init(
        title: String = "", userName: String = "", password: String = "", url: String = "",
        notes: String = "", tagsText: String = "", expires: Date? = nil, iconID: Int = 0,
        customIconID: String? = nil, fields: [CustomFieldDraft] = [],
        attachments: [AttachmentDraft] = [], code: OneTimeCodeDraft? = nil,
        passkey: PasskeySummary? = nil
    ) {
        self.title = title
        self.userName = userName
        self.password = password
        self.url = url
        self.notes = notes
        self.tagsText = tagsText
        self.expires = expires
        self.iconID = iconID
        self.customIconID = customIconID
        self.fields = fields
        self.attachments = attachments
        self.code = code
        self.passkey = passkey
    }

    /// The tags as a list: split at commas and semicolons, trimmed, empty and repeated ones
    /// left out.
    /// The favorite's tag follows unless it was typed too.
    public var tags: [String] {
        let typed = tagsText.split(whereSeparator: { $0 == "," || $0 == ";" })
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        var seen = Set<String>()
        return (typed + favoriteTags).filter { seen.insert($0).inserted }
    }

    /// Empties every string (Swift strings cannot be wiped; this drops our references).
    mutating func clear() {
        self = EntryDraft()
    }
}

/// Why a custom field cannot be saved. Shown next to the field; carries no names.
public enum FieldProblem: Sendable, Equatable {
    case emptyName
    /// Another custom field has the same name.
    case duplicateName
    /// Title, UserName, Password, URL and Notes are the standard fields.
    case reservedName
    /// A name KeePass apps use for one-time codes or passkeys.
    case managedName
}

/// Draft of one entry in the editor.
@MainActor
@Observable
public final class EntryEditorModel {
    /// The standard fields, by their keys in the file.
    public static let standardNames: Set<String> = ["Title", "UserName", "Password", "URL", "Notes"]
    /// The standard icons go from 0 to this.
    public static let maxIconID = 68

    public let entryID: String
    /// The values being edited.
    public var draft: EntryDraft {
        didSet {
            if draft.password != oldValue.password { updateStrength() }
        }
    }
    /// The strength of the draft password; nil when it is empty.
    public private(set) var passwordStrength: StrengthEstimate?
    /// The last save or file read failed (no details: AGENTS.md rule 4).
    public private(set) var failed = false
    public private(set) var entryChanged = false
    /// Set after `save`, `cancel` or `discard`: the draft is empty and the model done.
    public private(set) var isClosed = false
    /// The entry is in the recycle bin.
    public private(set) var inRecycleBin = false
    /// Keep only metadata in the editor. Fetch image bytes as the picker scrolls.
    public private(set) var customIcons: [CustomIconInfo] = []
    /// Custom fields shown in clear text.
    public var revealedFields: Set<CustomFieldDraft.ID> = []

    /// The loaded state the draft is compared with.
    @ObservationIgnored private var original: EntryDraft
    /// Dropped by `discard()`.
    @ObservationIgnored private var editor: DatabaseEditor?

    /// The draft of entry `entryID` from an unlocked database; nil when it cannot be read.
    /// A generator whose Copy follows the clipboard rules of this session.
    public func makeGenerator() -> GeneratorModel {
        GeneratorModel(services: editor?.sessionServices)
    }

    public init?(editor: DatabaseEditor, entryID: String) {
        guard let loaded = try? Self.load(entryID, vault: editor.vault) else { return nil }
        self.entryID = entryID
        self.editor = editor
        self.original = loaded.draft
        self.draft = loaded.draft
        self.inRecycleBin = loaded.inRecycleBin
        customIcons = Self.usableIcons(editor.vault)
        updateStrength()
    }

    private static func usableIcons(_ vault: Vault) -> [CustomIconInfo] {
        var seen = Set<String>()
        return ((try? vault.customIcons()) ?? []).filter {
            $0.size > 0 && $0.size <= 256 * 1024 && seen.insert($0.id).inserted
        }
    }

    /// The group a new entry goes to; the one it went to after saving.
    public private(set) var destination: String?
    public var isNew: Bool { destination != nil }
    public private(set) var createdID: String?

    /// Cancel never creates a blank entry, even with auto-save enabled.
    public convenience init(editor: DatabaseEditor, newIn group: String) {
        var draft = EntryDraft()
        draft.userName = (try? editor.vault.databaseSettings().defaultUserName) ?? ""
        self.init(entryID: "", draft: draft)
        self.editor = editor
        customIcons = Self.usableIcons(editor.vault)
        destination = group
    }

    /// `group`, or the root when it was deleted since the form opened: an entry must not
    /// go into the recycle bin unseen, nor be refused for good.
    private static func openGroup(_ group: String, vault: Vault) throws -> String {
        let groups = try vault.groups()
        if groups.contains(where: { $0.id == group && !$0.isRecycleBin && !$0.inRecycleBin }) { return group }
        return groups.first { $0.parentId == nil }?.id ?? group
    }

    /// A draft over fixed values (previews, snapshots). Saving only closes it.
    public init(entryID: String, draft: EntryDraft) {
        self.entryID = entryID
        self.editor = nil
        self.original = draft
        self.draft = draft
        updateStrength()
    }

    private static func load(_ id: String, vault: Vault) throws -> (draft: EntryDraft, inRecycleBin: Bool) {
        let entry = try vault.entry(id: id)
        var draft = EntryDraft()
        // Values the snapshot leaves out (protected or sensitive) are revealed into the
        // draft for as long as the editor is open.
        func value(_ field: FieldInfo) throws -> String {
            guard field.hasValue else { return "" }
            // Also web addresses: a snapshot shows them without a password inside them, which
            // a save must not lose.
            let isAddress = field.name == "URL" || field.name.hasPrefix("KP2A_URL")
            if !isAddress, let value = field.value { return value }
            return try vault.revealString(id: id, field: field.name)
        }
        draft.code = try OneTimeCodeDraft.load(entry, vault: vault)
        draft.passkey = PasskeySummary(entry)
        for field in entry.fields {
            // Shown and changed as one thing, not field by field.
            if draft.code != nil, ManagedField.isCode(field.name) { continue }
            if draft.passkey != nil, ManagedField.isPasskey(field.name) { continue }
            switch field.name {
            case "Title": draft.title = try value(field)
            case "UserName": draft.userName = try value(field)
            case "Password": draft.password = try value(field)
            case "URL": draft.url = try value(field)
            case "Notes": draft.notes = try value(field)
            default:
                draft.fields.append(
                    CustomFieldDraft(
                        name: field.name, value: try value(field), isProtected: field.protected))
            }
        }
        draft.tagsText = entry.tags.filter { !EntryRow.isFavoriteTag($0) }.joined(separator: ", ")
        draft.favoriteTags = entry.tags.filter(EntryRow.isFavoriteTag)
        draft.expires = entry.expiresAt.map(Date.init(unixSeconds:))
        draft.iconID = Int(entry.iconId ?? 0)
        draft.customIconID = entry.customIconId
        draft.attachments = entry.attachments.map { AttachmentDraft(name: $0.name, size: $0.size) }
        return (draft, entry.inRecycleBin)
    }

    private func updateStrength() {
        passwordStrength =
            draft.password.isEmpty ? nil : estimateStrength(password: Data(draft.password.utf8))
    }

    // MARK: State

    /// The draft differs from the entry as loaded.
    public var isDirty: Bool { !isClosed && draft != original }

    /// What is wrong with custom field `id`, if anything.
    public func problem(for id: CustomFieldDraft.ID) -> FieldProblem? {
        guard let field = draft.fields.first(where: { $0.id == id }) else { return nil }
        if field.name.isEmpty { return .emptyName }
        if Self.standardNames.contains(field.name) { return .reservedName }
        // A leftover of a code or passkey, already in the entry, may stay as it is.
        if ManagedField.isCode(field.name) || ManagedField.isPasskey(field.name),
            !original.fields.contains(where: { $0.name == field.name })
        {
            return .managedName
        }
        if draft.fields.contains(where: { $0.id != id && $0.name == field.name }) {
            return .duplicateName
        }
        return nil
    }

    /// Neither a field nor the one-time code has a problem.
    public var isValid: Bool {
        draft.code?.problem == nil && draft.fields.allSatisfy { problem(for: $0.id) == nil }
    }

    public private(set) var importingFiles = false
    /// A new entry that nobody has filled in is nothing to save.
    public var canSave: Bool { !isClosed && !importingFiles && isValid && (!isNew || isDirty) }

    // MARK: Custom fields

    /// Adds an empty custom field and returns its id.
    @discardableResult
    public func addField() -> CustomFieldDraft.ID {
        let field = CustomFieldDraft(name: "", value: "", isProtected: false, protectionChosen: false)
        draft.fields.append(field)
        return field.id
    }

    /// Renames a field (saved as remove and set). Until the user sets the protect toggle,
    /// protection follows the name as the database would decide it.
    public func setName(_ name: String, of id: CustomFieldDraft.ID) {
        guard let index = draft.fields.firstIndex(where: { $0.id == id }) else { return }
        draft.fields[index].name = name
        if !draft.fields[index].protectionChosen {
            draft.fields[index].isProtected = defaultProtection(for: name)
        }
    }

    public func setValue(_ value: String, of id: CustomFieldDraft.ID) {
        guard let index = draft.fields.firstIndex(where: { $0.id == id }) else { return }
        draft.fields[index].value = value
    }

    public func setProtected(_ on: Bool, of id: CustomFieldDraft.ID) {
        guard let index = draft.fields.firstIndex(where: { $0.id == id }) else { return }
        draft.fields[index].isProtected = on
        draft.fields[index].protectionChosen = true
    }

    public func removeField(_ id: CustomFieldDraft.ID) {
        draft.fields.removeAll { $0.id == id }
        revealedFields.remove(id)
    }

    public func toggleReveal(_ id: CustomFieldDraft.ID) {
        if revealedFields.contains(id) { revealedFields.remove(id) } else { revealedFields.insert(id) }
    }

    /// Whether the database would store a field of this name protected.
    func defaultProtection(for name: String) -> Bool {
        guard !name.isEmpty else { return false }
        if let vault = editor?.vault, let protect = try? vault.shouldProtect(id: destination ?? entryID, field: name) {
            return protect
        }
        return false
    }

    // MARK: One-time code and passkey

    /// Starts a new code, in place of one the entry may have.
    public func addOneTimeCode() { draft.code = OneTimeCodeDraft(replaces: original.code != nil) }

    /// Takes a typed, pasted or scanned setup key or link.
    public func enterOneTimeCode(_ text: String) {
        guard !isClosed else { return }
        var code = draft.code.flatMap { $0.isUnreadable ? nil : $0 } ?? OneTimeCodeDraft(replaces: original.code != nil)
        code.enter(text)
        draft.code = code
    }

    /// Saving takes the entry's code away.
    public var removesOneTimeCode: Bool { original.code != nil && draft.code == nil }

    /// The entry had a passkey when the editor opened.
    public var hadPasskey: Bool { original.passkey != nil }

    /// Takes back removing the passkey.
    public func keepPasskey() { draft.passkey = original.passkey }

    // MARK: Attachments

    /// Adds (or replaces, by name) an attachment with `data`.
    public func addAttachment(name: String, data: Data) {
        let item = AttachmentDraft(name: name, size: UInt64(data.count), data: data)
        if let index = draft.attachments.firstIndex(where: { $0.name == name }) {
            draft.attachments[index] = item
        } else {
            draft.attachments.append(item)
        }
    }

    /// Stage a selection together. A failed read or a duplicate name must
    /// never silently replace an existing attachment or apply a partial batch.
    func importFiles(_ urls: [URL], reader: FileReader = FileReader()) async throws {
        guard !isClosed, !importingFiles else { throw PlatformError.readFailed }
        importingFiles = true
        defer { importingFiles = false }
        var names = Set(draft.attachments.map(\.name))
        var remaining = reader.maximumSize
        for item in draft.attachments {
            if let data = item.data {
                guard data.count <= remaining else { throw PlatformError.readFailed }
                remaining -= Int64(data.count)
            }
        }
        var staged: [(String, Data)] = []
        for url in urls {
            let name = url.lastPathComponent
            guard names.insert(name).inserted else { throw PlatformError.readFailed }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            let data = try await FileReader(maximumSize: remaining).read(url).data
            try Task.checkCancellation()
            guard !isClosed else { throw CancellationError() }
            remaining -= Int64(data.count)
            staged.append((name, data))
        }
        for (name, data) in staged { addAttachment(name: name, data: data) }
    }

    public func removeAttachment(_ name: String) {
        draft.attachments.removeAll { $0.name == name }
    }

    /// The bytes of attachment `name`, for a copy outside the database; nil when they cannot
    /// be read.
    public func attachmentData(_ name: String) -> Data? {
        guard let item = draft.attachments.first(where: { $0.name == name }) else { return nil }
        return item.data ?? (try? editor?.vault.attachment(id: entryID, name: name))
    }

    // MARK: Icon

    func customIconData(_ id: String) -> Data? {
        guard customIcons.contains(where: { $0.id == id }) else { return nil }
        return try? editor?.vault.customIcon(id: id)
    }

    func setCustomIcon(_ id: String) {
        guard customIcons.contains(where: { $0.id == id }) else { return }
        draft.customIconID = id
    }

    /// Picks standard icon `id` (0 to 68); a custom icon is dropped.
    public func setIcon(_ id: Int) {
        draft.iconID = min(max(id, 0), Self.maxIconID)
        draft.customIconID = nil
    }

    // MARK: Saving

    /// The vault can change while this draft is open (undo, history restore,
    /// browser save or merge). Changes to *other* entries are harmless.
    func matchesCurrentEntry() -> Bool {
        guard let editor, var current = try? Self.load(entryID, vault: editor.vault),
            current.inRecycleBin == inRecycleBin,
            current.draft.fields.elementsEqual(original.fields, by: {
                $0.name == $1.name && $0.value == $1.value && $0.isProtected == $1.isProtected
            })
        else { return false }
        // Custom field UUIDs belong only to the form, not to the underlying data.
        current.draft.fields = original.fields
        return current.draft == original
    }

    /// The edits that turn the loaded entry into the draft; empty when nothing changed.
    func changes() -> [EntryEdit] {
        var out: [EntryEdit] = []
        let standard: [(String, KeyPath<EntryDraft, String>)] = [
            ("Title", \.title), ("UserName", \.userName), ("Password", \.password),
            ("URL", \.url), ("Notes", \.notes),
        ]
        for (name, path) in standard
        where draft[keyPath: path] != original[keyPath: path]
            // A new entry has nothing yet, not even the default user name.
            || (isNew && !draft[keyPath: path].isEmpty)
        {
            // nil: the vault keeps the field's protection (or the database's default).
            out.append(.setField(name: name, value: draft[keyPath: path], protect: nil))
        }

        let before = Dictionary(original.fields.map { ($0.name, $0) }, uniquingKeysWith: { a, _ in a })
        let after = Set(draft.fields.map(\.name))
        for field in original.fields where !after.contains(field.name) {
            out.append(.removeField(name: field.name))
        }
        for field in draft.fields {
            if let old = before[field.name], old.value == field.value,
                old.isProtected == field.isProtected
            {
                continue
            }
            out.append(.setField(name: field.name, value: field.value, protect: field.isProtected))
        }

        if let edit = OneTimeCodeDraft.edit(from: original.code, to: draft.code) { out.append(edit) }
        if original.passkey != nil, draft.passkey == nil { out.append(.removePasskey) }

        let kept = Set(draft.attachments.map(\.name))
        for item in original.attachments where !kept.contains(item.name) {
            out.append(.removeAttachment(name: item.name))
        }
        for item in draft.attachments {
            guard let data = item.data else { continue }
            out.append(.setAttachment(name: item.name, data: data, protected: false))
        }

        let tags = draft.tags
        if tags != original.tags {
            out.append(.setTags(tags: tags.isEmpty ? nil : tags.joined(separator: ";")))
        }
        let expiry = draft.expires?.unixSeconds
        if expiry != original.expires?.unixSeconds {
            out.append(.setExpiry(expiresAt: expiry))
        }
        if draft.iconID != original.iconID || draft.customIconID != original.customIconID {
            out.append(
                .setIcon(
                    iconId: UInt32(clamping: draft.iconID), customIconId: draft.customIconID))
        }
        return out
    }

    /// Writes the changes as one edit (one history version) and closes the draft. False
    /// when the draft is invalid or the edit was refused; the draft stays open then.
    @discardableResult
    public func save() -> Bool {
        guard canSave else { return false }
        let edits = changes()
        if let destination, let editor {
            guard isDirty, !edits.isEmpty else { return false }
            do {
                let group = try Self.openGroup(destination, vault: editor.vault)
                let added = try editor.apply(.addEntry(groupId: group))
                guard let id = added.createdId
                else { failed = true; return false }
                // Both commands run synchronously on the main actor. Roll back
                // the insertion if the core refuses a field or attachment.
                do {
                    try editor.apply(.editEntry(entryId: id, changes: edits))
                } catch {
                    try editor.undo()
                    throw error
                }
                // One step for Undo, which would else leave the entry behind, empty.
                editor.joinUndo(2, from: added.revision - 1)
                createdID = id
                self.destination = group
            } catch {
                failed = true
                return false
            }
        } else if !edits.isEmpty, let editor {
            entryChanged = !matchesCurrentEntry()
            guard !entryChanged else { return false }
            do {
                try editor.apply(.editEntry(entryId: entryID, changes: edits))
            } catch {
                failed = true
                return false
            }
        }
        discard()
        return true
    }

    /// Drops the draft without writing anything.
    public func cancel() {
        discard()
    }

    /// Empties every draft value and forgets the database (close, lock).
    public func discard() {
        draft.clear()
        original.clear()
        passwordStrength = nil
        customIcons = []
        revealedFields = []
        editor = nil
        isClosed = true
    }

    // MARK: Entry actions

    /// Deleting this entry removes it for good (no recycle bin, or it is already there).
    public var deletesPermanently: Bool {
        guard let editor else { return false }
        return EntryActions.deletesPermanently(entryID, editor: editor)
    }

    /// Copies the entry as saved (not the draft); returns the copy's id.
    @discardableResult
    public func duplicate() -> String? {
        guard let editor else { return nil }
        do {
            return try EntryActions.duplicate(entryID, editor: editor)
        } catch {
            failed = true
            return nil
        }
    }

    /// Moves the entry to the recycle bin (or removes it, see `deletesPermanently`) and
    /// closes the draft.
    @discardableResult
    public func delete() -> DeletionKind? {
        guard let editor else { return nil }
        entryChanged = !matchesCurrentEntry()
        guard !entryChanged else { return nil }
        do {
            let kind = try EntryActions.delete(entryID, editor: editor)
            discard()
            return kind
        } catch {
            failed = true
            return nil
        }
    }
}

/// Entry actions shared by the editor and the detail column.
@MainActor
enum EntryActions {
    static func duplicate(_ id: String, editor: DatabaseEditor) throws -> String? {
        try editor.apply(.duplicateEntry(entryId: id)).createdId
    }

    static func delete(_ id: String, editor: DatabaseEditor) throws -> DeletionKind? {
        try editor.apply(.deleteEntry(entryId: id)).deletion
    }

    /// True when deleting `id` cannot be undone by the recycle bin.
    static func deletesPermanently(_ id: String, editor: DatabaseEditor) -> Bool {
        let vault = editor.vault
        guard let entry = try? vault.entry(id: id) else { return false }
        if entry.inRecycleBin { return true }
        return !((try? vault.databaseSettings().recycleBinEnabled) ?? true)
    }
}

/// SF Symbols standing in for KeePass's 69 standard icons (by index).
public enum StandardIcon {
    public static let symbols: [String] = [
        "key", "globe", "exclamationmark.triangle", "server.rack", "pin",  // 0-4
        "person.2", "puzzlepiece", "note.text", "network", "person.text.rectangle",  // 5-9
        "doc.text", "camera", "antenna.radiowaves.left.and.right", "key.2.on.ring", "bolt",  // 10-14
        "scanner", "star.circle", "opticaldisc", "display", "envelope",  // 15-19
        "gearshape", "doc.on.clipboard", "doc.badge.plus", "rectangle.on.rectangle",
        "bolt.trianglebadge.exclamationmark",  // 20-24
        "tray", "externaldrive", "internaldrive", "doc.questionmark", "lock.rectangle",  // 25-29
        "terminal", "printer", "square.grid.2x2", "play.circle", "slider.horizontal.3",  // 30-34
        "desktopcomputer", "archivebox", "building.columns", "pc", "clock",  // 35-39
        "magnifyingglass", "flag", "memorychip", "trash", "note",  // 40-44
        "xmark.circle", "info.circle", "shippingbox", "folder", "folder.fill",  // 45-49
        "doc.zipper", "lock.open", "lock.doc", "checkmark.circle", "pencil",  // 50-54
        "photo", "book", "list.bullet", "person.badge.key", "wrench.and.screwdriver",  // 55-59
        "house", "star", "pawprint", "leaf", "apple.logo",  // 60-64
        "w.circle", "dollarsign.circle", "checkmark.seal", "candybarphone",  // 65-68
    ]

    /// The symbol for standard icon `id`; the key for an unknown one.
    public static func symbol(_ id: Int) -> String {
        symbols.indices.contains(id) ? symbols[id] : symbols[0]
    }
}
