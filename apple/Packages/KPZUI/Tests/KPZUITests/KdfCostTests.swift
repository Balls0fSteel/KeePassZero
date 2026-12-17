// A file that asks for an unusually expensive key derivation stops before the KDF and asks
// (M2 review: a hostile file can ask for an hour or 4 GiB before anything is checked).

import Foundation
import KPZCore
import KPZPlatform
import Testing

@testable import KPZUI

/// A copy of the KDBX 3.1 fixture (password `demopass`) whose AES-KDF rounds are set to
/// `rounds`. KDBX 3.1 has no header check before the KDF: the hostile case.
private func fixtureWithRounds(_ rounds: UInt64) throws -> URL {
    var bytes = try Data(contentsOf: fixtureURL("k3_aeskdf6000_salsa20_pw.kdbx"))
    // TransformRounds: field id 6, length 8, value 6000.
    var record = Data([0x06, 0x08, 0x00])
    withUnsafeBytes(of: UInt64(6000).littleEndian) { record.append(contentsOf: $0) }
    let range = try #require(bytes.range(of: record))
    withUnsafeBytes(of: rounds.littleEndian) {
        bytes.replaceSubrange((range.lowerBound + 3)..<range.upperBound, with: $0)
    }
    let dir = FileManager.default.temporaryDirectory
        .appending(path: "KPZUITests-\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let url = dir.appending(path: "heavy.kdbx")
    try bytes.write(to: url)
    return url
}

@MainActor
@Test func anUnusualKdfCostAsksFirst() async throws {
    let url = try fixtureWithRounds(4_000_000_000)
    defer { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
    let t = TestApp()
    let session = t.app.open(url: url)

    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.state == .locked)
    #expect(session.library == nil)
    let cost = try #require(session.unlockForm.unusualCost)
    #expect(!cost.isArgon2)
    #expect(cost.rounds == 4_000_000_000)
    #expect(session.unlockForm.password == fastPassword)  // kept for "Unlock Anyway"
    #expect(session.unlockForm.failure == nil)

    // Cancel: nothing runs, the password is gone.
    session.declineUnusualCost()
    #expect(session.unlockForm.unusualCost == nil)
    #expect(session.unlockForm.password.isEmpty)

    // Unlock Anyway: remembered for this database, and the KDF starts (cancelled here).
    session.unlockForm.password = fastPassword
    await session.unlock()
    #expect(session.unlockForm.unusualCost != nil)
    let run = Task { await session.approveUnusualCost() }
    #expect(await waitFor { session.state == .unlocking ? true : nil } != nil)
    session.cancelUnlock()
    await run.value
    #expect(session.state == .locked)
    #expect(session.unlockForm.unusualCost == nil)

    // Approved: the next unlock does not ask again.
    #expect(t.app.settings.isKdfCostApproved(cost.key, for: session.id))
    session.unlockForm.password = fastPassword
    let again = Task { await session.unlock() }
    #expect(await waitFor { session.state == .unlocking ? true : nil } != nil)
    #expect(session.unlockForm.unusualCost == nil)
    session.cancelUnlock()
    await again.value
    #expect(session.unlockForm.failure == nil, "\(String(describing: session.unlockForm.failure))")
}

@MainActor
@Test func anOrdinaryKdfCostDoesNotAsk() async {
    let t = TestApp()
    let session = await t.unlocked()
    #expect(session.state == .unlocked)
    #expect(session.unlockForm.unusualCost == nil)
}
