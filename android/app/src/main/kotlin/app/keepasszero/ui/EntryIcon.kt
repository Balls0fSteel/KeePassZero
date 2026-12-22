package app.keepasszero.ui

import android.graphics.BitmapFactory
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.ffi.VaultException

/** Decoded custom icons of the open database; null marks one that is no picture. */
class IconCache {
    val images = mutableStateMapOf<String, ImageBitmap?>()

    suspend fun load(app: AppModel, id: String) {
        if (id in images) return
        val image = try {
            app.session?.read { vault -> decode(vault.customIcon(id)) }
        } catch (_: VaultException) {
            null
        }
        images[id] = image
    }

    fun clear() = images.clear()

    private fun decode(bytes: ByteArray): ImageBitmap? {
        // The file decides the size of the picture: never decode more than a small one.
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
        val side = maxOf(options.outWidth, options.outHeight)
        if (side <= 0) return null
        options.inJustDecodeBounds = false
        options.inSampleSize = maxOf(1, Integer.highestOneBit(maxOf(1, side / 128)))
        return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)?.asImageBitmap()
    }
}

@Composable
fun EntryIcon(app: AppModel, iconId: UInt?, customIconId: String?, size: Dp = 40.dp) {
    if (customIconId != null) LaunchedEffect(customIconId) { app.icons.load(app, customIconId) }
    val image = customIconId?.let { app.icons.images[it] }
    Box(
        Modifier
            .size(size)
            .clip(RoundedCornerShape(size / 3.4f))
            .background(MaterialTheme.colorScheme.secondaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        if (image != null) {
            Image(image, null, Modifier.size(size * 0.6f))
        } else {
            Icon(
                painterResource(standardIcon(iconId?.toInt() ?: 0)), null,
                Modifier.size(size * 0.55f), MaterialTheme.colorScheme.onSecondaryContainer,
            )
        }
    }
}

/** KeePass's 69 standard icons, by meaning, in our own drawings. */
val standardIcons: List<Int> = listOf(
    R.drawable.ic_key, R.drawable.ic_globe, R.drawable.ic_warning, R.drawable.ic_server, R.drawable.ic_pin,
    R.drawable.ic_person, R.drawable.ic_puzzle, R.drawable.ic_note, R.drawable.ic_globe, R.drawable.ic_card,
    R.drawable.ic_note, R.drawable.ic_camera, R.drawable.ic_wifi, R.drawable.ic_key, R.drawable.ic_bolt,
    R.drawable.ic_scan, R.drawable.ic_star, R.drawable.ic_disc, R.drawable.ic_computer, R.drawable.ic_mail,
    R.drawable.ic_settings, R.drawable.ic_note, R.drawable.ic_note, R.drawable.ic_computer, R.drawable.ic_bolt,
    R.drawable.ic_mail, R.drawable.ic_database, R.drawable.ic_database, R.drawable.ic_note, R.drawable.ic_lock,
    R.drawable.ic_code, R.drawable.ic_printer, R.drawable.ic_list, R.drawable.ic_flag, R.drawable.ic_settings,
    R.drawable.ic_computer, R.drawable.ic_archive, R.drawable.ic_bank, R.drawable.ic_computer, R.drawable.ic_clock,
    R.drawable.ic_search, R.drawable.ic_flag, R.drawable.ic_chip, R.drawable.ic_delete, R.drawable.ic_note,
    R.drawable.ic_close, R.drawable.ic_info, R.drawable.ic_archive, R.drawable.ic_folder, R.drawable.ic_folder,
    R.drawable.ic_archive, R.drawable.ic_lock, R.drawable.ic_lock, R.drawable.ic_done, R.drawable.ic_edit,
    R.drawable.ic_image, R.drawable.ic_book, R.drawable.ic_list, R.drawable.ic_person, R.drawable.ic_wrench,
    R.drawable.ic_home, R.drawable.ic_star, R.drawable.ic_star, R.drawable.ic_star, R.drawable.ic_star,
    R.drawable.ic_book, R.drawable.ic_card, R.drawable.ic_done, R.drawable.ic_phone,
)

@DrawableRes
fun standardIcon(id: Int): Int = standardIcons.getOrElse(id) { R.drawable.ic_key }
