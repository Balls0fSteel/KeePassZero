package app.keepasszero.core

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import java.util.UUID

/**
 * Copies carry a random mark, so our own clip is recognised without reading its text (which
 * would show the "pasted" message). From Android 10 an app without focus sees no clipboard at
 * all, not even the description; see [SecretClipboard.copy] for what happens then.
 */
internal class SystemClipboard(private val context: Context, private val settings: SettingsStore) : SecretClipboard {
    private val clipboard = context.getSystemService(ClipboardManager::class.java)
    private val handler = Handler(Looper.getMainLooper())
    private val clear = Runnable { clearIfOurs() }
    private var mark: String? = null

    @Synchronized
    override fun copy(value: ByteArray) {
        val mine = UUID.randomUUID().toString()
        val clip = ClipData.newPlainText(context.getString(R.string.core_clip_label), String(value, Charsets.UTF_8))
        clip.description.extras = PersistableBundle().apply {
            // ClipDescription.EXTRA_IS_SENSITIVE, which has a name only since Android 13.
            putBoolean("android.content.extra.IS_SENSITIVE", true)
            putString(MARK, mine)
        }
        clipboard.setPrimaryClip(clip)
        mark = mine
        handler.removeCallbacks(clear)
        Wakeups.cancel(context, Wakeups.CLIPBOARD)
        val delay = settings.current.value.clipboardSeconds * 1000L
        if (delay > 0) {
            handler.postDelayed(clear, delay)
            Wakeups.schedule(context, Wakeups.CLIPBOARD, delay)
        }
    }

    @Synchronized
    override fun clearIfOurs() {
        if (mark != null) clearUnlessForeign()
    }

    /** Also for a job that woke a new process, which knows no mark. */
    @Synchronized
    fun clearUnlessForeign() {
        val seen = clipboard.primaryClipDescription
        // Not visible: someone else's clip cannot be told from ours, and ours must go.
        val ours = seen == null || seen.extras?.getString(MARK).let { it != null && (mark == null || it == mark) }
        if (ours) clipboard.clearPrimaryClip()
        mark = null
        handler.removeCallbacks(clear)
        Wakeups.cancel(context, Wakeups.CLIPBOARD)
    }

    private companion object {
        const val MARK = "app.keepasszero.mark"
    }
}
