package app.keepasszero

import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.View
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.keepasszero.ui.Root
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val model: AppModel by viewModels {
        viewModelFactory {
            initializer { with(application as KeePassZeroApp) { AppModel(core, saves) } }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // Before anything is drawn; the setting may lift it afterwards.
        block(model.core.settings.current.value.blockScreenshots)
        lifecycleScope.launch {
            model.core.settings.current.map { it.blockScreenshots }.distinctUntilChanged().collect(::block)
        }
        if (Build.VERSION.SDK_INT >= 33) setRecentsScreenshotEnabled(false)
        // Our own forms are nothing for autofill services or the system's text understanding.
        window.decorView.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        if (Build.VERSION.SDK_INT >= 30) {
            window.decorView.importantForContentCapture = View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS
        }
        model.begin(withFile = savedInstanceState == null && receive(intent))
        setContent { Root(model) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun onResume() {
        super.onResume()
        model.returned()
    }

    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) model.wasAway = true
    }

    override fun onUserInteraction() {
        super.onUserInteraction()
        model.core.sessions.userActive()
    }

    private fun block(screenshots: Boolean) {
        if (screenshots) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    /** A database from a file app (then true), or a one-time-code link. */
    private fun receive(intent: Intent): Boolean {
        val data = intent.data
        // The recent apps send the first intent again: that file or link was dealt with.
        val isRepeated = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        setIntent(Intent(this, javaClass))
        if (intent.action != Intent.ACTION_VIEW || data == null || isRepeated) return false
        when (data.scheme?.lowercase()) {
            "otpauth" -> model.receiveLink(data.toString())
            "content", "file" -> {
                model.open(data)
                return true
            }
        }
        return false
    }
}
