package app.keepasszero.fill.autofill

import app.keepasszero.fill.NewLogin

/** The login on its way from the service to the save page: in memory, never in an intent. */
internal object PendingSave {
    private var login: NewLogin? = null

    @Synchronized
    fun put(next: NewLogin) {
        login?.wipe()
        login = next
    }

    @Synchronized
    fun take(): NewLogin? = login.also { login = null }
}
