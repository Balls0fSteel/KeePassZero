package app.vaultbadger.fill

import android.content.Context
import androidx.annotation.VisibleForTesting
import app.vaultbadger.core.Core
import app.vaultbadger.core.CoreServices
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

/** What the pages and services of this module share. */
internal object Fill {
    /** For work that must end properly after its page is gone, such as a save. */
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    @VisibleForTesting
    var testServices: CoreServices? = null

    fun services(context: Context): CoreServices = testServices ?: Core.start(context.applicationContext)
}
