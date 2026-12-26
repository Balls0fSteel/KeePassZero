package app.keepasszero.fill.ui

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import org.junit.Assert.assertTrue
import org.junit.Test

class AppThemeTest {
    private fun contrast(a: Color, b: Color): Float {
        val (high, low) = listOf(a.luminance(), b.luminance()).sortedDescending()
        return (high + 0.05f) / (low + 0.05f)
    }

    /** WCAG AA: 4.5 for text, 3 for the outlines of controls. */
    @Test
    fun everyPairCanBeRead() = listOf("light" to lightColors, "dark" to darkColors).forEach { (name, it) ->
        val grounds = with(it) {
            listOf(surface, surfaceContainerLowest, surfaceContainerLow, surfaceContainer, surfaceContainerHigh, surfaceContainerHighest)
        }
        val onGrounds = with(it) { listOf(onSurface, onSurfaceVariant, primary, tertiary, error) }
        val pairs = grounds.flatMap { ground -> onGrounds.map { text -> text to ground } } + it.ownPairs()
        pairs.forEachIndexed { index, (text, ground) ->
            val found = contrast(text, ground)
            assertTrue("$name, pair $index: $found", found >= 4.5f)
        }
        assertTrue(name, contrast(it.outline, it.surface) >= 3f && contrast(it.outline, it.surfaceContainer) >= 3f)
    }

    private fun ColorScheme.ownPairs() = listOf(
        onPrimary to primary, onPrimaryContainer to primaryContainer, onSecondary to secondary, onSecondaryContainer to secondaryContainer,
        onTertiary to tertiary, onTertiaryContainer to tertiaryContainer, onError to error, onErrorContainer to errorContainer,
        onBackground to background, inverseOnSurface to inverseSurface, inversePrimary to inverseSurface,
    )
}
