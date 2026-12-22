package com.enclave.app.sync

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.BatteryManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import com.enclave.app.SyncService
import com.enclave.app.core.Core
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Owns the P2P sync lifecycle: the core's network, its sync loop and the
 * foreground service that keeps both alive while the app is backgrounded.
 *
 * The user's choice and background policy are device-local (SharedPreferences) —
 * properties of this phone, not of the vault, so they are not vault settings.
 */
object SyncController {
    private const val PREFS = "enclave-sync"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_POLICY = "policy"

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var loop: Job? = null

    /** Set by the Sync screen's "Sync now" button; cleared on lock/disable. */
    @Volatile
    private var manualOverride = false

    @Volatile
    private var receiverInstalled = false

    /** Exposed as Compose state so the UI can react to the toggle. */
    var enabled by mutableStateOf(false)
        private set

    var policy by mutableStateOf(SyncPolicy.ALWAYS)
        private set

    /** Why sync is enabled but not running right now (policy not satisfied). */
    var blockedReason by mutableStateOf<String?>(null)
        private set

    fun refresh(context: Context) {
        val prefs = prefs(context)
        enabled = prefs.getBoolean(KEY_ENABLED, false)
        policy = SyncPolicy.fromId(prefs.getString(KEY_POLICY, null))
    }

    /** Start (or restart) the network, the loop and the service if allowed. */
    fun enable(context: Context) {
        prefs(context).edit().putBoolean(KEY_ENABLED, true).apply()
        enabled = true
        manualOverride = false
        applyPolicy(context)
    }

    /** Turn sync off: stop the loop, the network and the service. */
    fun disable(context: Context) {
        prefs(context).edit().putBoolean(KEY_ENABLED, false).apply()
        enabled = false
        manualOverride = false
        blockedReason = null
        stopRuntime(context)
    }

    /** Stop for a locked vault but keep the choice, so unlock can re-arm it. */
    fun pause(context: Context) {
        manualOverride = false
        blockedReason = null
        stopRuntime(context)
    }

    /** Re-arm after unlock or a process restart when sync was on. */
    fun resumeIfEnabled(context: Context) {
        refresh(context)
        installReceiver(context)
        if (enabled) applyPolicy(context)
    }

    fun setPolicy(context: Context, next: SyncPolicy) {
        policy = next
        manualOverride = false
        prefs(context).edit().putString(KEY_POLICY, next.id).apply()
        applyPolicy(context)
    }

    /** "Sync now": run once under any policy for the rest of this session. */
    fun syncNow(context: Context) {
        manualOverride = true
        applyPolicy(context)
    }

    /**
     * Re-evaluate the policy against the current charging/Wi-Fi state. Called
     * on unlock, policy changes, power/connectivity broadcasts and the Sync
     * screen's poll while it is open.
     */
    fun applyPolicy(context: Context) {
        val app = context.applicationContext
        installReceiver(app)
        refresh(app)
        if (!enabled) {
            blockedReason = null
            stopRuntime(app)
            return
        }
        val unlocked = runCatching { Core.ffi.isUnlocked() }.getOrDefault(false)
        if (!unlocked) {
            blockedReason = null
            stopRuntime(app)
            return
        }
        val conditions = readConditions(app)
        if (syncAllowed(policy, conditions, manualOverride)) {
            blockedReason = null
            startRuntime(app)
        } else {
            blockedReason = syncBlockedReason(policy, conditions, manualOverride)
            stopRuntime(app)
        }
    }

    /** Used by [SyncService] on restart to honour the policy without the UI. */
    internal fun serviceAllowed(context: Context): Boolean {
        val prefs = prefs(context)
        if (!prefs.getBoolean(KEY_ENABLED, false)) return false
        val currentPolicy = SyncPolicy.fromId(prefs.getString(KEY_POLICY, null))
        return manualOverride || syncAllowed(currentPolicy, readConditions(context), false)
    }

    private fun startRuntime(context: Context) {
        if (loop?.isActive == true) return
        scope.launch {
            runCatching { Core.ffi.startNetwork(deviceName()) }
            if (loop?.isActive != true) {
                loop = scope.launch { runCatching { Core.ffi.runSyncLoop() } }
            }
        }
        startService(context)
    }

    private fun stopRuntime(context: Context) {
        loop?.cancel()
        loop = null
        scope.launch { runCatching { Core.ffi.stopNetwork() } }
        context.stopService(Intent(context, SyncService::class.java))
    }

    private fun startService(context: Context) {
        val intent = Intent(context, SyncService::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.startForegroundService(intent)
        } else {
            context.startService(intent)
        }
    }

    private fun readConditions(context: Context): SyncConditions {
        val battery = context.getSystemService(Context.BATTERY_SERVICE) as? BatteryManager
        val charging = battery?.isCharging == true
        val connectivity =
            context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
        val capabilities = connectivity?.activeNetwork?.let(connectivity::getNetworkCapabilities)
        val unmeteredWifi = capabilities != null &&
            capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
            capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
        return SyncConditions(charging = charging, unmeteredWifi = unmeteredWifi)
    }

    private fun installReceiver(context: Context) {
        if (receiverInstalled) return
        receiverInstalled = true
        val app = context.applicationContext
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent?) {
                applyPolicy(app)
            }
        }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_POWER_CONNECTED)
            addAction(Intent.ACTION_POWER_DISCONNECTED)
            addAction(ConnectivityManager.CONNECTIVITY_ACTION)
        }
        runCatching {
            ContextCompat.registerReceiver(app, receiver, filter, ContextCompat.RECEIVER_EXPORTED)
        }.onFailure { receiverInstalled = false }
    }

    private fun prefs(context: Context) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun deviceName(): String = (Build.MODEL ?: "Android").take(40)
}
