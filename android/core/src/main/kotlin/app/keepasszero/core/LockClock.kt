package app.keepasszero.core

/**
 * When an open database must lock. Times are `elapsedRealtime`, which goes on while the phone
 * sleeps; timers do not, so this is asked again whenever we come back.
 */
internal class LockClock {
    private var leftAt: Long? = null
    private var stay = 0L
    private var lastTouch = 0L
    private var expectedUntil: Long? = null
    private var isExpectedStay = false

    fun touched(now: Long) {
        lastTouch = now
    }

    fun expectReturn(now: Long) {
        expectedUntil = now + LEAVE_WITHIN
    }

    /** The last screen stopped. A rotation stops it too, and starts it again at once. */
    fun left(now: Long, limit: Long, rotating: Boolean) {
        leftAt = now
        isExpectedStay = !rotating && expectedUntil?.let { now <= it } == true
        stay = maxOf(limit, if (isExpectedStay) EXPECTED_STAY else 0, if (rotating) ROTATION else 0)
    }

    fun returned(now: Long) {
        if (isExpectedStay) expectedUntil = null
        isExpectedStay = false
        leftAt = null
        lastTouch = now
    }

    /** Milliseconds until the lock; 0 or less: now; null: no lock is due. */
    fun remaining(now: Long, idleLimit: Long): Long? {
        val left = leftAt
        if (left != null) return left + stay - now
        return if (idleLimit > 0) lastTouch + idleLimit - now else null
    }

    private companion object {
        const val LEAVE_WITHIN = 10_000L
        const val EXPECTED_STAY = 120_000L
        const val ROTATION = 3_000L
    }
}
