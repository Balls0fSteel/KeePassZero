package app.keepasszero.core

import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class HalfWrittenTest {
    private val head = byteArrayOf(3, 0xD9.toByte(), 0xA2.toByte(), 0x9A.toByte(), 0x67, 0xFB.toByte(), 0x4B, 0xB5.toByte(), 1, 0, 4, 0)
    private fun version(seed: Int, size: Int) = head + Random(seed).nextBytes(size)
    private val old = version(1, 500)
    private val new = version(2, 700)

    @Test
    fun whatAnInterruptedWriteLeaves() {
        assertTrue(isHalfWritten(ByteArray(0), null, null))
        assertTrue(isHalfWritten(new.copyOf(300), new, old))
        assertTrue(isHalfWritten(new.copyOf(300), new, null))
        assertTrue(isHalfWritten(old.copyOf(499), null, old))
        // Written over the old bytes without truncating.
        assertTrue(isHalfWritten(new.copyOf(100) + old.copyOfRange(100, old.size), new, old))
        assertTrue(isHalfWritten(old + new.copyOfRange(old.size, new.size), old, new))
        // The size reached the disk, the content did not.
        assertTrue(isHalfWritten(new.copyOf(400) + ByteArray(new.size - 400), new, old))
        assertTrue(isHalfWritten(ByteArray(600), new, old))
    }

    @Test
    fun whatIsAVersionOfItsOwn() {
        assertFalse(isHalfWritten(old, new, old))
        assertFalse(isHalfWritten(new, new, old))
        val other = version(3, 500)
        assertFalse(isHalfWritten(other, new, old))
        assertFalse(isHalfWritten(other.copyOf(200), new, old))
        assertFalse(isHalfWritten("text".toByteArray(), new, old))
        assertFalse(isHalfWritten(old + byteArrayOf(9), new, old))
    }

    @Test
    fun formatVersion() {
        assertEquals(4, kdbxMajor(old))
        assertNull(kdbxMajor(old.copyOf(11)))
        assertNull(kdbxMajor(ByteArray(40)))
    }
}
