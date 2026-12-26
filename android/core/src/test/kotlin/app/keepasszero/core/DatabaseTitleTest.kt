package app.keepasszero.core

import org.junit.Assert.assertEquals
import org.junit.Test

class DatabaseTitleTest {
    @Test
    fun theNameForPeopleHasNoEnding() {
        assertEquals("Mine", titleOf("Mine.kdbx"))
        assertEquals("Mine", titleOf("Mine.KDBX"))
        assertEquals("Mine.kdbx (1)", titleOf("Mine.kdbx (1)"))
        assertEquals(".kdbx", titleOf(".kdbx"))
    }
}
