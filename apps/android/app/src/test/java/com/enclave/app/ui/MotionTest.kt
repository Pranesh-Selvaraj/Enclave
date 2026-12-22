package com.enclave.app.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MotionTest {
    @Test
    fun reduceMotionHonoursEitherTheAppSwitchOrTheSystemSetting() {
        assertFalse(effectiveReduceMotion(inApp = false, systemAnimatorsEnabled = true))
        assertTrue(effectiveReduceMotion(inApp = true, systemAnimatorsEnabled = true))
        assertTrue(effectiveReduceMotion(inApp = false, systemAnimatorsEnabled = false))
        assertTrue(effectiveReduceMotion(inApp = true, systemAnimatorsEnabled = false))
    }

    @Test
    fun transitionDurationsCollapseToZeroUnderReduceMotion() {
        assertEquals(350, motionDuration(reduceMotion = false, 350))
        assertEquals(0, motionDuration(reduceMotion = true, 350))
    }
}
