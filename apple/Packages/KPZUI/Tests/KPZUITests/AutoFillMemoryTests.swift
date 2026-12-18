// The AutoFill extension's memory (M6): peak physical footprint of the process while a
// vault opens, for Argon2 at 64 MiB and 256 MiB, and for a quick unlock (no KDF). Each
// figure needs a fresh process (the allocator keeps freed memory around), so the test runs
// one case per run, chosen with KPZ_MEASURE_MEMORY:
//
//   KPZ_MEASURE_MEMORY=open64|open256|quick256 swift test --filter measureUnlockFootprint
//
// Without the variable it does nothing. The 256 MiB database is made once in the
// temporary directory (synthetic, password "measure").

import Foundation
import KPZCore
import KPZPlatform
import Synchronization
import Testing

@testable import KPZUI

/// Samples the footprint on a background thread every millisecond while `body` runs.
/// Returns the footprint before and the peak, in MiB.
private func footprintAround(_ body: () throws -> Void) rethrows -> (base: Double, peak: Double) {
    let base = ProcessMemory.footprint() ?? 0
    let state = Mutex<(running: Bool, peak: UInt64)>((true, base))
    let sampler = Thread {
        while state.withLock({ $0.running }) {
            let now = ProcessMemory.footprint() ?? 0
            state.withLock { $0.peak = max($0.peak, now) }
            usleep(500)
        }
    }
    sampler.start()
    try body()
    let after = ProcessMemory.footprint() ?? 0
    let peak = state.withLock { s in
        s.running = false
        s.peak = max(s.peak, after)
        return s.peak
    }
    return (Double(base) / 1_048_576, Double(peak) / 1_048_576)
}

private let measureCase = ProcessInfo.processInfo.environment["KPZ_MEASURE_MEMORY"]

/// The 256 MiB Argon2id database and quick-unlock material for it, made once.
private func largeDatabase() throws -> (bytes: Data, material: Data) {
    let dir = FileManager.default.temporaryDirectory.appending(path: "KPZMemoryMeasure")
    let file = dir.appending(path: "argon2id-256m.kdbx")
    let materialFile = dir.appending(path: "argon2id-256m.material")
    if let bytes = try? Data(contentsOf: file), let material = try? Data(contentsOf: materialFile) {
        return (bytes, material)
    }
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    let settings = NewVaultSettings(
        name: "Measure", kdf: .argon2id(memory: 256 * 1_048_576, iterations: 2, parallelism: 2))
    let vault = try Vault.create(settings: settings, credentials: .password("measure"))
    let bytes = try vault.save()
    vault.lock()
    let opened = try Vault.open(bytes: bytes, credentials: .password("measure"))
    let material = try opened.quickUnlockMaterial()
    opened.lock()
    try bytes.write(to: file)
    try material.write(to: materialFile)
    return (bytes, material)
}

@Test(.enabled(if: measureCase != nil))
func measureUnlockFootprint() throws {
    let label: String
    let figures: (base: Double, peak: Double)
    switch measureCase {
    case "open64":
        // Fixture: Argon2d, 64 MiB, 2 passes, 2 lanes.
        let bytes = try Data(contentsOf: fixtureURL("k40_argon2d64m_aes_pw_totp.kdbx"))
        label = "open, Argon2d 64 MiB"
        figures = try footprintAround {
            try Vault.open(bytes: bytes, credentials: .password("test")).lock()
        }
    case "open256":
        let (bytes, _) = try largeDatabase()
        label = "open, Argon2id 256 MiB"
        figures = try footprintAround {
            try Vault.open(bytes: bytes, credentials: .password("measure")).lock()
        }
    case "quick256":
        let (bytes, material) = try largeDatabase()
        label = "quick unlock, Argon2id 256 MiB file"
        var path: UnlockPath?
        figures = try footprintAround {
            let vault = try Vault.openWithQuickUnlock(bytes: bytes, material: material)
            path = try vault.unlockPath()
            vault.lock()
        }
        #expect(path == .quickUnlockWithoutKdf)
    default:
        Issue.record("unknown KPZ_MEASURE_MEMORY case")
        return
    }
    print(
        String(
            format: "KPZ memory: %@: footprint %.1f MiB before, peak %.1f MiB (+%.1f)", label,
            figures.base, figures.peak, figures.peak - figures.base))
}
