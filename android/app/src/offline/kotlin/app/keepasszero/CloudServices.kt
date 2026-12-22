package app.keepasszero

import android.content.Context
import app.keepasszero.core.Cloud

/** None: this app has no network code and no permission for the internet (D38). */
@Suppress("UNUSED_PARAMETER")
fun cloudServices(context: Context): List<Cloud> = emptyList()
