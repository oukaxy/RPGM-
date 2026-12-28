package id.rpgtl.app.ui

import id.rpgtl.app.ui.common.TwoTapConfirmController
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TwoTapConfirmTest {

    @Test
    fun armsExecutesExpiresAndResetsOnKeyChange() {
        var now = 1_000L
        val ctrl = TwoTapConfirmController(windowMs = 5_000L, clockMs = { now })

        // First tap arms, does not execute
        assertFalse(ctrl.tap("reset"))
        assertTrue(ctrl.isArmed("reset"))

        // Second tap within 5s executes and disarms
        now += 4_999L
        assertTrue(ctrl.tap("reset"))
        assertFalse(ctrl.isArmed("reset"))

        // Auto-expires after 5s without executing
        assertFalse(ctrl.tap("delete"))
        now += 5_000L
        assertFalse(ctrl.isArmed("delete"))
        assertFalse(ctrl.tap("delete"))

        // Switching key resets arm state to the new key
        assertFalse(ctrl.tap("other"))
        assertFalse(ctrl.isArmed("delete"))
        assertTrue(ctrl.isArmed("other"))
    }
}
