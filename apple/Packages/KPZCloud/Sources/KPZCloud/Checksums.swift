// The checksums by which the services describe a file. They tell whether a transfer is
// whole; they are no protection against anyone.

import CryptoKit
import Foundation

/// OneDrive's, after Microsoft's published description: 160 bits; byte i is xored in at bit
/// 11 * i (mod 160), and the length into the last 64 bits.
func quickXorHash(_ data: Data) -> Data {
    var hash = [UInt8](repeating: 0, count: 20)
    var bit = 0
    data.withUnsafeBytes { bytes in
        for byte in bytes {
            let value = UInt16(byte) << UInt16(bit & 7)
            let at = bit >> 3
            hash[at] ^= UInt8(truncatingIfNeeded: value)
            hash[at == 19 ? 0 : at + 1] ^= UInt8(truncatingIfNeeded: value >> 8)
            bit += 11
            if bit >= 160 { bit -= 160 }
        }
    }
    for i in 0..<8 { hash[12 + i] ^= UInt8(truncatingIfNeeded: UInt64(data.count) >> UInt64(8 * i)) }
    return Data(hash)
}

/// Dropbox's: SHA-256 of the SHA-256 of every 4 MiB.
func dropboxHash(_ data: Data) -> String {
    var whole = SHA256()
    for part in parts(of: data, size: 4 << 20) {
        whole.update(data: Data(SHA256.hash(data: data[part.shifted(to: data)])))
    }
    return hex(whole.finalize())
}

func hex(_ bytes: some Sequence<UInt8>) -> String {
    bytes.map { String(format: "%02x", $0) }.joined()
}

/// The offsets of `data` in steps of `size`.
func parts(of data: Data, size: Int) -> [Range<Int>] {
    stride(from: 0, to: data.count, by: size).map { $0..<min($0 + size, data.count) }
}

extension Range<Int> {
    func shifted(to data: Data) -> Range<Int> {
        (lowerBound + data.startIndex)..<(upperBound + data.startIndex)
    }
}
