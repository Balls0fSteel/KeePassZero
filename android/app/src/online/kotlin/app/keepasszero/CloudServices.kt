package app.keepasszero

import android.content.Context
import app.keepasszero.cloud.Clouds

/** The services this app can reach itself (D35). The offline app has its own version of this. */
fun cloudServices(context: Context) =
    Clouds.start(context, BuildConfig.ONEDRIVE_CLIENT_ID, BuildConfig.DROPBOX_APP_KEY, BuildConfig.GOOGLE_CLIENT_ID)
