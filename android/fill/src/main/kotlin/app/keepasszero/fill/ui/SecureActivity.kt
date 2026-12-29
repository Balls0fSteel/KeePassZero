package app.keepasszero.fill.ui

import android.os.Build
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.addCallback
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import app.keepasszero.core.CoreServices
import app.keepasszero.fill.Fill

/** A page over another app: kept out of screenshots and safe from windows drawn over it. */
abstract class SecureActivity : ComponentActivity() {
    protected lateinit var services: CoreServices
        private set

    final override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        services = Fill.services(this)
        if (services.settings.current.value.blockScreenshots) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
        window.decorView.filterTouchesWhenObscured = true
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) window.setHideOverlayWindows(true)
        enableEdgeToEdge()
        onBackPressedDispatcher.addCallback(this) { close() }
        if (prepare()) setContent { AppTheme { PrivateTyping { Page() } } }
    }

    /** Reads the request. False when it was answered or refused, and no page is needed. */
    protected open fun prepare(): Boolean = true

    @Composable
    protected abstract fun Page()

    /** The close button and the back gesture. */
    protected open fun close() = finish()

    override fun onUserInteraction() {
        super.onUserInteraction()
        services.sessions.userActive()
    }
}
