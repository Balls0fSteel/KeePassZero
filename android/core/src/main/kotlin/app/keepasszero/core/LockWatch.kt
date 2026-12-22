package app.keepasszero.core

import android.app.Activity
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock

/** Locks when the screen goes off, after a time in the background, and after a time untouched. */
internal class LockWatch(private val context: Context, private val settings: SettingsStore) :
    Application.ActivityLifecycleCallbacks {
    var isOpen: () -> Boolean = { false }
    var lock: () -> Unit = {}

    private val clock = LockClock()
    private val handler = Handler(Looper.getMainLooper())
    private val check = Runnable { enforce() }

    /** Every activity of the app counts, also the ones autofill and passkeys open. */
    private var started = 0

    fun install(app: Application) {
        app.registerActivityLifecycleCallbacks(this)
        val screenOff = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = lock()
        }
        // A system broadcast: it arrives without exporting the receiver.
        app.registerReceiver(screenOff, IntentFilter(Intent.ACTION_SCREEN_OFF))
    }

    private fun time() = SystemClock.elapsedRealtime()

    private fun remaining() = synchronized(clock) {
        clock.remaining(time(), settings.current.value.idleLockMinutes * 60_000L)
    }

    /** Locks when it is time to, else looks again at that time. */
    fun enforce() {
        if (!isOpen()) return
        val left = remaining()
        if (left != null && left <= 0) lock() else schedule(left)
    }

    private fun schedule(left: Long?) {
        handler.removeCallbacks(check)
        if (left != null) handler.postDelayed(check, left)
    }

    fun opened() {
        synchronized(clock) { clock.touched(time()) }
        // We may have been left while the key was derived.
        if (started == 0) Wakeups.schedule(context, Wakeups.LOCK, remaining())
        enforce()
    }

    fun closed() {
        handler.removeCallbacks(check)
        Wakeups.cancel(context, Wakeups.LOCK)
    }

    fun touched() = synchronized(clock) { clock.touched(time()) }

    fun expectReturn() = synchronized(clock) { clock.expectReturn(time()) }

    override fun onActivityCreated(activity: Activity, state: Bundle?) = enforce()

    override fun onActivityStarted(activity: Activity) {
        // Before anything is drawn: the time may have passed while the process slept.
        enforce()
        if (started++ == 0) {
            synchronized(clock) { clock.returned(time()) }
            Wakeups.cancel(context, Wakeups.LOCK)
            enforce()
        }
    }

    override fun onActivityStopped(activity: Activity) {
        started = maxOf(0, started - 1)
        if (started > 0) return
        val limit = settings.current.value.lockAfterSeconds * 1000L
        synchronized(clock) { clock.left(time(), limit, activity.isChangingConfigurations) }
        enforce()
        // Android stops our timers when it freezes the process; a job wakes it.
        if (isOpen()) Wakeups.schedule(context, Wakeups.LOCK, remaining())
    }

    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) = Unit
}
