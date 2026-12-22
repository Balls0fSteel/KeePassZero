package app.keepasszero.core

/**
 * True when [current] is what an interrupted write leaves, not another version: nothing, the
 * beginning of a version we hold, or the beginning of [new] followed by the rest of [old] or
 * by zeros. Every version starts with fresh random bytes, so another database never matches.
 */
internal fun isHalfWritten(current: ByteArray, new: ByteArray?, old: ByteArray?): Boolean {
    if (current.isEmpty()) return true
    if (old != null) {
        val same = commonStart(current, old)
        if (same == old.size && same == current.size) return false
        if (same == current.size) return true
    }
    if (new == null) return false
    val same = commonStart(current, new)
    if (same == current.size) return same < new.size
    if (old != null && current.size == old.size && sameFrom(same, current, old)) return true
    return (same until current.size).all { current[it] == 0.toByte() }
}

private fun commonStart(a: ByteArray, b: ByteArray): Int {
    val end = minOf(a.size, b.size)
    var i = 0
    while (i < end && a[i] == b[i]) i++
    return i
}

private fun sameFrom(start: Int, a: ByteArray, b: ByteArray) =
    (start until a.size).all { a[it] == b[it] }

/** The outer header's major version (3 or 4); null when the bytes are not KDBX. */
internal fun kdbxMajor(bytes: ByteArray): Int? {
    val signature = intArrayOf(0x03, 0xD9, 0xA2, 0x9A, 0x67, 0xFB, 0x4B, 0xB5)
    if (bytes.size < 12 || signature.indices.any { bytes[it] != signature[it].toByte() }) return null
    return (bytes[10].toInt() and 0xFF) or ((bytes[11].toInt() and 0xFF) shl 8)
}
