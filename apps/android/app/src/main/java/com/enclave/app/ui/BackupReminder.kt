package com.enclave.app.ui

import android.content.Context

/** Days without a vault export before the home screen nudges; local only. */
const val BACKUP_REMINDER_INTERVAL_DAYS = 7
private const val DAY_MS = 86_400_000L

/**
 * Whether the home screen should nudge for a vault export. [lastBackupAt] and
 * [firstSeenAt] are epoch millis; the baseline is the last backup, or when the
 * vault was first seen if there has never been one. [dismissedAt] snoozes the
 * reminder for one interval from the dismissal.
 */
internal fun shouldRemindBackup(
    now: Long,
    lastBackupAt: Long?,
    firstSeenAt: Long?,
    dismissedAt: Long?,
    intervalDays: Int = BACKUP_REMINDER_INTERVAL_DAYS,
): Boolean {
    val baseline = lastBackupAt ?: firstSeenAt ?: return false
    val interval = intervalDays.coerceAtLeast(1) * DAY_MS
    if (now - baseline < interval) return false
    if (dismissedAt != null && dismissedAt >= baseline && now - dismissedAt < interval) {
        return false
    }
    return true
}

/**
 * Device-local backup-export bookkeeping (`enclave-app` prefs). It records
 * when a backup was last exported and when the reminder was first seen or
 * snoozed, and never sends or syncs anything.
 */
object BackupReminder {
    private const val PREFS = "enclave-app"
    private const val KEY_LAST_BACKUP = "last_backup_at"
    private const val KEY_FIRST_SEEN = "backup_reminder_first_seen_at"
    private const val KEY_DISMISSED = "backup_reminder_dismissed_at"

    fun due(context: Context, now: Long = System.currentTimeMillis()): Boolean {
        val prefs = prefs(context)
        val lastBackup = prefs.getLong(KEY_LAST_BACKUP, 0L).takeIf { it > 0L }
        var firstSeen = prefs.getLong(KEY_FIRST_SEEN, 0L).takeIf { it > 0L }
        if (firstSeen == null && lastBackup == null) {
            firstSeen = now
            prefs.edit().putLong(KEY_FIRST_SEEN, now).apply()
        }
        val dismissed = prefs.getLong(KEY_DISMISSED, 0L).takeIf { it > 0L }
        return shouldRemindBackup(now, lastBackup, firstSeen, dismissed)
    }

    fun recordBackup(context: Context, now: Long = System.currentTimeMillis()) {
        prefs(context).edit()
            .putLong(KEY_LAST_BACKUP, now)
            .putLong(KEY_FIRST_SEEN, now)
            .remove(KEY_DISMISSED)
            .apply()
    }

    fun dismiss(context: Context, now: Long = System.currentTimeMillis()) {
        prefs(context).edit().putLong(KEY_DISMISSED, now).apply()
    }

    fun lastBackupSummary(context: Context, now: Long = System.currentTimeMillis()): String {
        val last = prefs(context).getLong(KEY_LAST_BACKUP, 0L).takeIf { it > 0L }
            ?: return "No vault backup exported yet."
        val days = ((now - last).coerceAtLeast(0L) / DAY_MS).toInt()
        return when (days) {
            0 -> "Last backup exported today."
            1 -> "Last backup exported yesterday."
            else -> "Last backup exported $days days ago."
        }
    }

    private fun prefs(context: Context) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
}
