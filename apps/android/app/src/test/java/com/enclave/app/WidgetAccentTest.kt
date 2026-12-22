package com.enclave.app

import androidx.compose.ui.graphics.Color
import com.enclave.app.ui.Accent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WidgetAccentTest {
    @Test
    fun presetsAndCustomAccentsResolveToDayAndNightPairs() {
        val violet = resolveWidgetAccent("violet", 0)
        assertEquals(Accent.VIOLET.light, violet.day)
        assertEquals(Accent.VIOLET.dark, violet.night)

        val custom = resolveWidgetAccent("custom", 0xFF123456.toInt())
        assertEquals(Color(0xFF123456), custom.day)
        assertTrue("night variant lightens the custom colour", custom.night.red > custom.day.red)

        // Unknown or missing ids fall back to the default violet preset.
        assertEquals(Accent.VIOLET.light, resolveWidgetAccent(null, 0).day)
        assertEquals(Accent.VIOLET.light, resolveWidgetAccent("nope", 0).day)
        // A custom accent without a stored colour falls back to the preset default.
        assertEquals(Accent.VIOLET.light, resolveWidgetAccent("custom", 0).day)
    }

    @Test
    fun onAccentInkKeepsContrastForLightAndDarkFills() {
        assertEquals(Color.White, widgetOnAccent(Color(0xFF123456)))
        assertEquals(Color(0xFF1A1A1A), widgetOnAccent(Color(0xFFFBBF24)))
    }
}
