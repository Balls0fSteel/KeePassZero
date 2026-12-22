package app.keepasszero.cloud

/**
 * The checksum OneDrive gives for every file, after Microsoft's published description: 160 bits;
 * byte i is xored in at bit 11 * i (mod 160), and the length into the last 64 bits. It
 * tells whether a transfer is whole. It is no protection against anyone.
 */
internal fun quickXorHash(bytes: ByteArray): ByteArray {
    val hash = ByteArray(20)
    var bit = 0
    for (byte in bytes) {
        val value = (byte.toInt() and 0xff) shl (bit and 7)
        val at = bit shr 3
        hash[at] = (hash[at].toInt() xor value).toByte()
        val next = if (at == 19) 0 else at + 1
        hash[next] = (hash[next].toInt() xor (value shr 8)).toByte()
        bit += 11
        if (bit >= 160) bit -= 160
    }
    for (i in 0 until 8) hash[12 + i] = (hash[12 + i].toInt() xor (bytes.size.toLong() ushr (8 * i)).toInt()).toByte()
    return hash
}
