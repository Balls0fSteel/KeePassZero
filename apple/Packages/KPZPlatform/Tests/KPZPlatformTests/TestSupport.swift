// Helpers shared by the KPZPlatform tests.

import Foundation

@testable import KPZPlatform

/// A UserDefaults suite of its own, empty, for one test.
func freshDefaults() -> UserDefaults {
    let name = "KPZPlatformTests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defaults.removePersistentDomain(forName: name)
    return defaults
}

/// A new empty directory under the temporary directory; removed by the caller.
func makeTemporaryDirectory() throws -> URL {
    let url = FileManager.default.temporaryDirectory
        .appendingPathComponent("KPZPlatformTests-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    return url
}

/// A mutable value the tests change between calls of an injected closure.
@MainActor
final class Box<Value> {
    var value: Value
    init(_ value: Value) { self.value = value }
}
