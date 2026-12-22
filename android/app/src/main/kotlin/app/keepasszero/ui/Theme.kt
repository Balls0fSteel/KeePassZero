package app.keepasszero.ui

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext

// The teal, mint and night blue of the app icon.
private val light = lightColorScheme(
    primary = Color(0xFF05667A),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFB4EBF5),
    onPrimaryContainer = Color(0xFF001F27),
    inversePrimary = Color(0xFF83D3E3),
    secondary = Color(0xFF4A6268),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFCDE7EE),
    onSecondaryContainer = Color(0xFF051F24),
    tertiary = Color(0xFF006B5A),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFF9DF3DE),
    onTertiaryContainer = Color(0xFF00201A),
    background = Color(0xFFF5FAFC),
    onBackground = Color(0xFF171C1E),
    surface = Color(0xFFF5FAFC),
    onSurface = Color(0xFF171C1E),
    surfaceVariant = Color(0xFFDBE4E7),
    onSurfaceVariant = Color(0xFF3F484B),
    outline = Color(0xFF6F797C),
    outlineVariant = Color(0xFFBFC8CB),
    inverseSurface = Color(0xFF2B3133),
    inverseOnSurface = Color(0xFFECF2F4),
    surfaceTint = Color(0xFF05667A),
    surfaceBright = Color(0xFFF5FAFC),
    surfaceDim = Color(0xFFD5DBDD),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color(0xFFEFF5F7),
    surfaceContainer = Color(0xFFE9EFF1),
    surfaceContainerHigh = Color(0xFFE3E9EB),
    surfaceContainerHighest = Color(0xFFDEE3E6),
)

private val dark = darkColorScheme(
    primary = Color(0xFF83D3E3),
    onPrimary = Color(0xFF003640),
    primaryContainer = Color(0xFF004E5C),
    onPrimaryContainer = Color(0xFFB4EBF5),
    inversePrimary = Color(0xFF05667A),
    secondary = Color(0xFFB1CBD2),
    onSecondary = Color(0xFF1C3439),
    secondaryContainer = Color(0xFF334A50),
    onSecondaryContainer = Color(0xFFCDE7EE),
    tertiary = Color(0xFF7AF6DC),
    onTertiary = Color(0xFF00382E),
    tertiaryContainer = Color(0xFF005143),
    onTertiaryContainer = Color(0xFF9DF3DE),
    background = Color(0xFF0C1518),
    onBackground = Color(0xFFDEE3E6),
    surface = Color(0xFF0C1518),
    onSurface = Color(0xFFDEE3E6),
    surfaceVariant = Color(0xFF3F484B),
    onSurfaceVariant = Color(0xFFBFC8CB),
    outline = Color(0xFF899295),
    outlineVariant = Color(0xFF3F484B),
    inverseSurface = Color(0xFFDEE3E6),
    inverseOnSurface = Color(0xFF2B3133),
    surfaceTint = Color(0xFF83D3E3),
    surfaceBright = Color(0xFF343A3D),
    surfaceDim = Color(0xFF0C1518),
    surfaceContainerLowest = Color(0xFF070F12),
    surfaceContainerLow = Color(0xFF141D20),
    surfaceContainer = Color(0xFF182124),
    surfaceContainerHigh = Color(0xFF232B2E),
    surfaceContainerHighest = Color(0xFF2E3639),
)

@Composable
fun AppTheme(content: @Composable () -> Unit) {
    val isDark = isSystemInDarkTheme()
    val context = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT < 31 -> if (isDark) dark else light
        isDark -> dynamicDarkColorScheme(context)
        else -> dynamicLightColorScheme(context)
    }
    MaterialTheme(colorScheme = colors, content = content)
}
