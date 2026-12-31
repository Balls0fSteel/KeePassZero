package app.vaultbadger

import android.content.Context
import app.vaultbadger.core.Cloud

/** None: this app has no network code and no permission for the internet (D38). */
@Suppress("UNUSED_PARAMETER")
fun cloudServices(context: Context): List<Cloud> = emptyList()
