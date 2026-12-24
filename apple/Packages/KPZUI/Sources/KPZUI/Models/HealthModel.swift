// Password health of an open database: weak, reused and expired passwords. The core does
// the checking on this device; nothing is sent (D1).

import Foundation
import KPZCore
import Observation

/// The report behind the Password Health page and what the user can do about it.
@MainActor
@Observable
public final class HealthModel {
    public private(set) var report: HealthReport?
    public private(set) var isChecking = false
    /// The passwords could not be checked, or an entry could not be left out (rule 4: no
    /// details).
    public private(set) var failed = false
    @ObservationIgnored private let editor: DatabaseEditor
    /// Only the newest check shows its result.
    @ObservationIgnored private var generation = 0

    public init(editor: DatabaseEditor) { self.editor = editor }

    /// Checks every password again.
    public func refresh() async {
        generation += 1
        let current = generation
        isChecking = true
        let vault = editor.vault
        let now = editor.sessionServices.now().unixSeconds
        let result = try? await offMain { try vault.health(nowUnix: now) }
        guard current == generation else { return }
        isChecking = false
        if let result { report = result }
        failed = result == nil
    }

    /// Leaves an entry out of the checks, or takes it back. An ordinary edit, saved in the
    /// file, so that other apps leave it out too.
    public func setChecked(_ checked: Bool, entry id: String) async {
        do {
            try editor.apply(
                .editEntry(entryId: id, changes: [.setPasswordChecked(checked: checked)]))
        } catch {
            failed = true
            return
        }
        await refresh()
    }

    /// Entries that share a password, one list per password.
    var reused: [[HealthItem]] {
        let shared = items.filter { $0.reuseGroup != nil }
        return Dictionary(grouping: shared) { $0.reuseGroup ?? 0 }
            .sorted { $0.key < $1.key }
            .map { Self.byTitle($0.value) }
    }

    /// Weakest first, as the core sorts them.
    var weak: [HealthItem] { items.filter { $0.weak != nil } }
    var expired: [HealthItem] { byDate(.expired) }
    var expiring: [HealthItem] { byDate(.soon) }
    var excluded: [EntrySummary] { report?.excluded ?? [] }
    /// Nothing to report; entries left out do not count as a problem.
    var isFine: Bool { report != nil && items.isEmpty }

    private var items: [HealthItem] { report?.items ?? [] }

    private func byDate(_ expiry: PasswordExpiry) -> [HealthItem] {
        items.filter { $0.expiry == expiry }
            .sorted { ($0.entry.expiresAt ?? 0) < ($1.entry.expiresAt ?? 0) }
    }

    private static func byTitle(_ items: [HealthItem]) -> [HealthItem] {
        items.sorted {
            ($0.entry.title ?? "").localizedStandardCompare($1.entry.title ?? "") == .orderedAscending
        }
    }
}
