package com.enclave.app.ai

import com.enclave.app.core.Core

/** Reads/writes AI settings from the vault's encrypted settings table. */
object AiSettings {
    fun load(): AiConfig = AiConfig.fromValues { key ->
        runCatching { Core.ffi.getSetting(key) }.getOrNull()
    }

    fun save(config: AiConfig) {
        for ((key, value) in config.settingPairs()) {
            Core.ffi.setSetting(key, value)
        }
    }
}
