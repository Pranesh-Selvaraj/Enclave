package com.enclave.app.sync

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SyncPolicyTest {
    private val unpluggedWifi = SyncConditions(charging = false, unmeteredWifi = true)
    private val chargingMetered = SyncConditions(charging = true, unmeteredWifi = false)

    @Test
    fun alwaysRunsAndManualOnlyRunsWhenAsked() {
        assertTrue(syncAllowed(SyncPolicy.ALWAYS, unpluggedWifi, manualOverride = false))
        assertFalse(syncAllowed(SyncPolicy.MANUAL, unpluggedWifi, manualOverride = false))
        assertTrue(syncAllowed(SyncPolicy.MANUAL, unpluggedWifi, manualOverride = true))
        assertEquals(
            "Manual sync — tap Sync now to start.",
            syncBlockedReason(SyncPolicy.MANUAL, unpluggedWifi, manualOverride = false),
        )
        assertNull(syncBlockedReason(SyncPolicy.MANUAL, unpluggedWifi, manualOverride = true))
    }

    @Test
    fun chargingAndWifiPoliciesFollowTheirCondition() {
        assertFalse(syncAllowed(SyncPolicy.CHARGING, unpluggedWifi, manualOverride = false))
        assertTrue(syncAllowed(SyncPolicy.CHARGING, chargingMetered, manualOverride = false))
        assertTrue(
            syncBlockedReason(SyncPolicy.CHARGING, unpluggedWifi, manualOverride = false)
                .orEmpty()
                .contains("charger"),
        )

        assertTrue(syncAllowed(SyncPolicy.WIFI, unpluggedWifi, manualOverride = false))
        assertFalse(syncAllowed(SyncPolicy.WIFI, chargingMetered, manualOverride = false))
        assertTrue(
            syncBlockedReason(SyncPolicy.WIFI, chargingMetered, manualOverride = false)
                .orEmpty()
                .contains("Wi-Fi"),
        )
        assertNull(
            "Sync now overrides a condition for this session",
            syncBlockedReason(SyncPolicy.CHARGING, unpluggedWifi, manualOverride = true),
        )
    }
}
