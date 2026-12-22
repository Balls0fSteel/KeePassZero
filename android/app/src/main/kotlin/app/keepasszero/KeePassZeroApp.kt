package app.keepasszero

import android.app.Application
import app.keepasszero.cloud.Clouds
import app.keepasszero.core.Core
import app.keepasszero.core.CoreServices
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

class KeePassZeroApp : Application() {
    /** Tests replace it before they start the activity. */
    lateinit var core: CoreServices

    /** A save goes on when the activity is gone. */
    val saves = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate() {
        super.onCreate()
        core = Core.start(
            this,
            Clouds.start(this, BuildConfig.ONEDRIVE_CLIENT_ID, BuildConfig.DROPBOX_APP_KEY, BuildConfig.GOOGLE_CLIENT_ID),
        )
    }
}
