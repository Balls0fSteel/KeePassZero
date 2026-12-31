package app.vaultbadger

import android.app.Application
import app.vaultbadger.core.Core
import app.vaultbadger.core.CoreServices
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

class VaultBadgerApp : Application() {
    /** Tests replace it before they start the activity. */
    lateinit var core: CoreServices

    /** A save goes on when the activity is gone. */
    val saves = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate() {
        super.onCreate()
        core = Core.start(this, cloudServices(this))
    }
}
