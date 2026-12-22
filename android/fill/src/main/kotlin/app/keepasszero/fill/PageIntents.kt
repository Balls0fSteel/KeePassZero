package app.keepasszero.fill

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import java.util.concurrent.atomic.AtomicInteger
import kotlin.random.Random

/** Intents for the system to open one of our pages with, for a request it is answering. */
internal object PageIntents {
    const val DATABASE = "database"
    const val ENTRY = "entry"

    // Two requests must never share a pending intent: the later one would change the first.
    private val codes = AtomicInteger(Random.nextInt())

    fun of(context: Context, page: Class<out Activity>, fill: Intent.() -> Unit = {}): PendingIntent {
        // Mutable, because the system adds the request. The page is named, so the intent can
        // go nowhere else.
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        return PendingIntent.getActivity(
            context,
            codes.getAndIncrement(),
            Intent(context, page).apply(fill),
            mutable or PendingIntent.FLAG_CANCEL_CURRENT,
        )
    }
}
