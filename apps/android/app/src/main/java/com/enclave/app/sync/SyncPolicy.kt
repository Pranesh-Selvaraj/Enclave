package com.enclave.app.sync

/** When sync is allowed to run automatically on this device. */
enum class SyncPolicy(val id: String, val label: String, val detail: String) {
    ALWAYS("always", "Always", "Sync whenever Enclave is unlocked."),
    CHARGING("charging", "Charging only", "Sync only while the phone is charging."),
    WIFI("wifi", "Wi-Fi only", "Sync only on unmetered Wi-Fi (not mobile data or metered hotspots)."),
    MANUAL("manual", "Manual", "Do not start sync automatically; tap Sync now on the Sync screen.");

    companion object {
        fun fromId(id: String?): SyncPolicy = entries.firstOrNull { it.id == id } ?: ALWAYS
    }
}

internal data class SyncConditions(val charging: Boolean, val unmeteredWifi: Boolean)

/** Pure policy rule shared by the controller, the service and unit tests. */
internal fun syncAllowed(
    policy: SyncPolicy,
    conditions: SyncConditions,
    manualOverride: Boolean,
): Boolean = manualOverride || when (policy) {
    SyncPolicy.ALWAYS -> true
    SyncPolicy.CHARGING -> conditions.charging
    SyncPolicy.WIFI -> conditions.unmeteredWifi
    SyncPolicy.MANUAL -> false
}

internal fun syncBlockedReason(
    policy: SyncPolicy,
    conditions: SyncConditions,
    manualOverride: Boolean,
): String? {
    if (syncAllowed(policy, conditions, manualOverride)) return null
    return when (policy) {
        SyncPolicy.ALWAYS -> null
        SyncPolicy.CHARGING -> "Waiting for the charger to start syncing."
        SyncPolicy.WIFI -> "Waiting for unmetered Wi-Fi to start syncing."
        SyncPolicy.MANUAL -> "Manual sync — tap Sync now to start."
    }
}
