package app.keepasszero.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LockClockTest {
    private val idle = 300_000L
    private val clock = LockClock().apply { touched(0) }

    @Test
    fun idleCountsFromTheLastTouch() {
        assertEquals(idle, clock.remaining(0, idle))
        clock.touched(1000)
        assertEquals(idle - 1000, clock.remaining(2000, idle))
        assertNull(clock.remaining(2000, 0))
    }

    @Test
    fun awayCountsFromLeavingAndIdleDoesNot() {
        clock.left(1000, 60_000, rotating = false)
        assertEquals(60_000L, clock.remaining(1000, 1))
        assertEquals(-5000L, clock.remaining(66_000, idle))
        clock.returned(20_000)
        assertEquals(idle, clock.remaining(20_000, idle))
    }

    @Test
    fun zeroIsAtOnceButARotationIsNotLeaving() {
        clock.left(1000, 0, rotating = false)
        assertEquals(0L, clock.remaining(1000, idle))
        clock.returned(1000)
        clock.left(1000, 0, rotating = true)
        assertEquals(3000L, clock.remaining(1000, idle))
    }

    @Test
    fun anExpectedReturnIsGoodForOneStay() {
        clock.expectReturn(1000)
        clock.left(2000, 0, rotating = false)
        assertEquals(120_000L, clock.remaining(2000, idle))
        clock.returned(3000)
        clock.left(3500, 0, rotating = false)
        assertEquals(0L, clock.remaining(3500, idle))
    }

    @Test
    fun anExpectedReturnLapsesAndNeverShortens() {
        clock.expectReturn(1000)
        clock.left(11_001, 0, rotating = false)
        assertEquals(0L, clock.remaining(11_001, idle))
        clock.returned(12_000)
        clock.expectReturn(12_000)
        clock.left(12_000, 600_000, rotating = false)
        assertEquals(600_000L, clock.remaining(12_000, idle))
    }

    @Test
    fun aRotationDoesNotUseItUp() {
        clock.expectReturn(1000)
        clock.left(1100, 0, rotating = true)
        clock.returned(1200)
        clock.left(1300, 0, rotating = false)
        assertEquals(120_000L, clock.remaining(1300, idle))
    }
}
