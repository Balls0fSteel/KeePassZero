// The colours of every page, in the app and in the pages it shows over other apps.

package app.keepasszero.fill.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

/** The teal, mint and night blue of the app icon. AppThemeTest checks that every pair can be read. */
internal val lightColors = lightColorScheme(
    primary = Color(0xFF056673),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFB0ECF2),
    onPrimaryContainer = Color(0xFF001F24),
    inversePrimary = Color(0xFF5CD6C8),
    secondary = Color(0xFF486367),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFCBE8EB),
    onSecondaryContainer = Color(0xFF041F22),
    tertiary = Color(0xFF3D5F8F),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFD5E3FF),
    onTertiaryContainer = Color(0xFF001C3A),
    error = Color(0xFFB3261E),
    onError = Color.White,
    errorContainer = Color(0xFFF9DEDC),
    onErrorContainer = Color(0xFF410E0B),
    background = Color(0xFFF5FAFB),
    onBackground = Color(0xFF161D1E),
    surface = Color(0xFFF5FAFB),
    onSurface = Color(0xFF161D1E),
    surfaceVariant = Color(0xFFDAE4E6),
    onSurfaceVariant = Color(0xFF3E484A),
    outline = Color(0xFF6E797B),
    outlineVariant = Color(0xFFBEC8CA),
    inverseSurface = Color(0xFF2B3132),
    inverseOnSurface = Color(0xFFECF2F3),
    surfaceTint = Color(0xFF056673),
    surfaceBright = Color(0xFFF5FAFB),
    surfaceDim = Color(0xFFD5DBDC),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFEFF5F6),
    surfaceContainer = Color(0xFFE8F0F1),
    surfaceContainerHigh = Color(0xFFE1E9EB),
    surfaceContainerHighest = Color(0xFFDAE3E5),
)

internal val darkColors = darkColorScheme(
    primary = Color(0xFF5CD6C8),
    onPrimary = Color(0xFF003731),
    primaryContainer = Color(0xFF00504A),
    onPrimaryContainer = Color(0xFF9BF2E5),
    inversePrimary = Color(0xFF056673),
    secondary = Color(0xFFB0CCD0),
    onSecondary = Color(0xFF1B3438),
    secondaryContainer = Color(0xFF2E484C),
    onSecondaryContainer = Color(0xFFCBE8EB),
    tertiary = Color(0xFFA6C8FF),
    onTertiary = Color(0xFF06305E),
    tertiaryContainer = Color(0xFF24476F),
    onTertiaryContainer = Color(0xFFD5E3FF),
    error = Color(0xFFF2B8B5),
    onError = Color(0xFF601410),
    errorContainer = Color(0xFF8C1D18),
    onErrorContainer = Color(0xFFF9DEDC),
    background = Color(0xFF0C1517),
    onBackground = Color(0xFFDDE4E5),
    surface = Color(0xFF0C1517),
    onSurface = Color(0xFFDDE4E5),
    surfaceVariant = Color(0xFF3E484A),
    onSurfaceVariant = Color(0xFFBEC8CA),
    outline = Color(0xFF889294),
    outlineVariant = Color(0xFF3E484A),
    inverseSurface = Color(0xFFDDE4E5),
    inverseOnSurface = Color(0xFF2B3132),
    surfaceTint = Color(0xFF5CD6C8),
    surfaceBright = Color(0xFF333B3D),
    surfaceDim = Color(0xFF0C1517),
    surfaceContainerLowest = Color(0xFF070F11),
    surfaceContainerLow = Color(0xFF131C1E),
    surfaceContainer = Color(0xFF172123),
    surfaceContainerHigh = Color(0xFF212B2E),
    surfaceContainerHighest = Color(0xFF2C3639),
)

/**
 * Our own colours, never those of the wallpaper: every KeePassZero looks alike (D42), and a page
 * that asks for the master password should look like ours each time.
 */
@Composable
fun AppTheme(content: @Composable () -> Unit) =
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) darkColors else lightColors, content = content)
