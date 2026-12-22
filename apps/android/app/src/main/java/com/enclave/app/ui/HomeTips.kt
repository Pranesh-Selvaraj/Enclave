package com.enclave.app.ui

import android.content.Context

/**
 * One-time first-run tips. These are device-local (SharedPreferences) and
 * never synced: they only describe what this install has already shown.
 */
object HomeTips {
    private const val PREFS = "enclave-app"
    private const val KEY_LONG_PRESS_TIP_SEEN = "long_press_tip_seen"

    fun longPressTipSeen(context: Context): Boolean =
        prefs(context).getBoolean(KEY_LONG_PRESS_TIP_SEEN, false)

    fun markLongPressTipSeen(context: Context) {
        prefs(context).edit().putBoolean(KEY_LONG_PRESS_TIP_SEEN, true).apply()
    }

    private fun prefs(context: Context) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}

/** The tip is shown once, only when there is at least one note to long-press. */
internal fun shouldShowLongPressTip(seen: Boolean, hasNotes: Boolean, loading: Boolean): Boolean =
    !seen && hasNotes && !loading
