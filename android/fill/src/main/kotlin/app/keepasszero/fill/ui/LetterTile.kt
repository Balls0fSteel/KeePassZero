package app.keepasszero.fill.ui

import android.content.Context
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.graphics.createBitmap
import app.keepasszero.ffi.entryBadge
import app.keepasszero.fill.R
import kotlin.math.roundToInt

/**
 * The tile that stands for an entry (D42), the same in every app: the letter of its [title], or a
 * [picture] in the tile's colours. Decoration only, so TalkBack does not read it.
 */
@Composable
fun LetterTile(title: String, modifier: Modifier = Modifier, size: Dp = 40.dp, @DrawableRes picture: Int? = null) {
    val dark = isSystemInDarkTheme()
    val badge = remember(title, dark) { entryBadge(title, dark) }
    Box(
        modifier.size(size).clip(tileShape(size)).background(Color(opaque(badge.background))).clearAndSetSemantics { },
        contentAlignment = Alignment.Center,
    ) {
        if (picture != null || badge.letter.isEmpty()) {
            Icon(painterResource(picture ?: R.drawable.fill_ic_key), null, Modifier.size(size * 0.55f), Color(opaque(badge.text)))
        } else {
            // The tile does not grow with the text size of the phone, so its letter does not either.
            val letter = with(LocalDensity.current) { (size * 0.46f).toSp() }
            Text(
                badge.letter, color = Color(opaque(badge.text)), fontSize = letter, lineHeight = letter,
                fontWeight = FontWeight.SemiBold, maxLines = 1,
            )
        }
    }
}

/** The core gives 0xRRGGBB. */
private fun opaque(rgb: UInt): Int = (rgb or 0xFF000000u).toInt()

fun tileShape(size: Dp) = RoundedCornerShape(size * 0.22f)

/** The same tile as a picture, for places that are drawn by the system. */
internal fun tileBitmap(context: Context, title: String): Bitmap {
    val dark = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES
    val badge = entryBadge(title, dark)
    val side = (32 * context.resources.displayMetrics.density).roundToInt()
    val bitmap = createBitmap(side, side)
    val canvas = Canvas(bitmap)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = opaque(badge.background) }
    val round = side * 0.22f
    canvas.drawRoundRect(0f, 0f, side.toFloat(), side.toFloat(), round, round, paint)
    if (badge.letter.isEmpty()) {
        val inset = (side * 0.22f).roundToInt()
        context.getDrawable(R.drawable.fill_ic_key)?.mutate()?.apply {
            setTint(opaque(badge.text))
            setBounds(inset, inset, side - inset, side - inset)
            draw(canvas)
        }
    } else {
        paint.color = opaque(badge.text)
        paint.typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
        paint.textSize = side * 0.5f
        paint.textAlign = Paint.Align.CENTER
        canvas.drawText(badge.letter, side / 2f, side / 2f - (paint.ascent() + paint.descent()) / 2, paint)
    }
    return bitmap
}
