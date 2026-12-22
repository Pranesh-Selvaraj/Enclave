package com.enclave.app.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BackupReminderTest {
    private val day = 86_400_000L
    private val t0 = 1_800_000_000_000L

    @Test
    fun nudgesOnlyAfterAWeekWithoutAnExport() {
        assertFalse(shouldRemindBackup(t0 + 6 * day, lastBackupAt = t0, firstSeenAt = t0, dismissedAt = null))
        assertTrue(shouldRemindBackup(t0 + 7 * day, lastBackupAt = t0, firstSeenAt = t0, dismissedAt = null))
    }

    @Test
    fun neverBackedUpUsesTheFirstSeenBaseline() {
        assertFalse(shouldRemindBackup(t0 + 7 * day, lastBackupAt = null, firstSeenAt = t0 + 2 * day, dismissedAt = null))
        assertTrue(shouldRemindBackup(t0 + 9 * day, lastBackupAt = null, firstSeenAt = t0 + 2 * day, dismissedAt = null))
        assertFalse(shouldRemindBackup(t0, lastBackupAt = null, firstSeenAt = null, dismissedAt = null))
    }

    @Test
    fun dismissSnoozesForOneIntervalAndAFreshBackupClearsIt() {
        val dueAt = t0 + 7 * day
        assertFalse(shouldRemindBackup(dueAt + 3 * day, lastBackupAt = t0, firstSeenAt = t0, dismissedAt = dueAt))
        assertTrue(shouldRemindBackup(dueAt + 7 * day, lastBackupAt = t0, firstSeenAt = t0, dismissedAt = dueAt))
        // A dismissal before the baseline no longer applies.
        assertTrue(shouldRemindBackup(dueAt, lastBackupAt = t0, firstSeenAt = t0, dismissedAt = t0 - day))
        // A backup taken after the due time resets the clock.
        assertFalse(shouldRemindBackup(dueAt + 6 * day, lastBackupAt = dueAt, firstSeenAt = t0, dismissedAt = dueAt))
    }
}
