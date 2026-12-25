package app.keepasszero.ui

import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import org.junit.Assert.assertTrue
import org.junit.Test

class WordsTest {
    /** Two changes in a row: the second "changed" is shown too, while the first is still there. */
    @Test
    fun theSameWordsAgainAreNews() {
        val note = mutableStateOf<Words?>(Words(1))
        var told = false
        val snapshot = Snapshot.takeMutableSnapshot(writeObserver = { told = true })
        snapshot.enter { note.value = Words(1) }
        snapshot.dispose()
        assertTrue(told)
    }
}
