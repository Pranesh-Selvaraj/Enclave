package com.enclave.app

/**
 * Screenshot policy (#199), pure so it is unit-testable without an Activity.
 *
 * Release builds block screenshots and screen recording everywhere, except
 * that the user may opt in to screenshots in notes. The vault gate, recovery
 * phrase, home, settings and other vault surfaces are always blocked in
 * release builds. Debug builds stay capturable so the device pass can take
 * screenshots.
 */
internal fun shouldBlockScreenshots(
    screenName: String,
    allowNoteScreenshots: Boolean,
    isDebug: Boolean,
): Boolean {
    if (isDebug) return false
    return if (screenName == "note") !allowNoteScreenshots else true
}
