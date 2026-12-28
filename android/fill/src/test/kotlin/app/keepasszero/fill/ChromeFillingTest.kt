package app.keepasszero.fill

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class ChromeFillingTest {
    @Test
    fun readsTheNumberChromeGives() {
        assertEquals(ChromeFilling.ON, chromeFilling(true) { 1 })
        assertEquals(ChromeFilling.OFF, chromeFilling(true) { 0 })
    }

    @Test
    fun doesNotGuessWithoutAKnownAnswer() {
        // An older Chrome hands back no cursor; a newer one might know more states.
        assertEquals(ChromeFilling.UNSAID, chromeFilling(true) { null })
        assertEquals(ChromeFilling.UNSAID, chromeFilling(true) { 2 })
    }

    @Test
    fun aFailingQuestionIsNoAnswer() {
        assertEquals(ChromeFilling.UNSAID, chromeFilling(true) { throw SecurityException() })
        assertEquals(ChromeFilling.UNSAID, chromeFilling(true) { throw IllegalArgumentException() })
    }

    @Test
    fun aChromeThatIsNotThereIsNotAsked() {
        var asked = false
        assertEquals(ChromeFilling.ABSENT, chromeFilling(false) { asked = true; 1 })
        assertFalse(asked)
    }
}
