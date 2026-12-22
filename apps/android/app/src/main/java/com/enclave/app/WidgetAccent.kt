package com.enclave.app

import android.content.Context
import android.content.res.Configuration
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.luminance
import com.enclave.app.ui.Accent

/** Day/night accent pair resolved from the user's selected accent preset or custom colour. */
internal data class WidgetAccentColors(val day: Color, val night: Color)

/**
 * Resolve the widget accent without touching the vault or the Compose app
 * state. This is pure so every widget can read it while the vault is locked.
 */
internal fun resolveWidgetAccent(accentId: String?, customArgb: Int): WidgetAccentColors {
    val accent = Accent.fromId(accentId)
    if (accent == Accent.CUSTOM) {
        val custom = if (customArgb != 0) Color(customArgb) else Accent.VIOLET.light
        return WidgetAccentColors(day = custom, night = lerp(custom, Color.White, 0.35f))
    }
    return WidgetAccentColors(day = accent.light, night = accent.dark)
}

/** Reads the device-local accent preference (safe while the vault is locked). */
internal fun widgetAccentColors(context: Context): WidgetAccentColors {
    val prefs = context.getSharedPreferences("enclave-app", Context.MODE_PRIVATE)
    return resolveWidgetAccent(
        accentId = prefs.getString("accent", null),
        customArgb = prefs.getInt("custom_accent", 0),
    )
}

/** Pick white or near-black ink for text on an accent fill by contrast. */
internal fun widgetOnAccent(background: Color): Color {
    val accent = background.luminance()
    val whiteContrast = 1.05f / (accent + 0.05f)
    val inkContrast = (accent + 0.05f) / 0.055f
    return if (whiteContrast >= inkContrast) Color.White else Color(0xFF1A1A1A)
}

/** Which accent to paint for the legacy RemoteViews widget under the system theme. */
internal fun legacyWidgetAccent(context: Context): Color {
    val colors = widgetAccentColors(context)
    val night = (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
        Configuration.UI_MODE_NIGHT_YES
    return if (night) colors.night else colors.day
}
