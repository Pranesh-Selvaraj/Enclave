package com.enclave.app.ui

import android.animation.ValueAnimator
import android.content.Context
import android.view.HapticFeedbackConstants
import android.view.View

/** Short haptic events the app performs when [Motion.hapticsEnabled] allows it. */
enum class HapticKind(val constant: Int) {
    Key(HapticFeedbackConstants.KEYBOARD_TAP),
    Confirm(HapticFeedbackConstants.CONFIRM),
    ToggleOn(HapticFeedbackConstants.TOGGLE_ON),
    ToggleOff(HapticFeedbackConstants.TOGGLE_OFF),
}

/**
 * Haptics and motion preferences. Haptic feedback is an in-app switch (the
 * platform still enforces its own feedback setting through
 * [View.performHapticFeedback]); reduce motion honours both the in-app switch
 * and the system animator setting.
 */
object Motion {
    fun reduceMotion(context: Context): Boolean =
        effectiveReduceMotion(AppPrefs.reduceMotion, ValueAnimator.areAnimatorsEnabled())

    fun hapticsEnabled(): Boolean = AppPrefs.hapticsEnabled

    fun tick(view: View, kind: HapticKind) {
        if (!AppPrefs.hapticsEnabled) return
        view.performHapticFeedback(kind.constant)
    }
}

/** Pure rule: either the in-app switch or the system animator setting suppresses motion. */
internal fun effectiveReduceMotion(inApp: Boolean, systemAnimatorsEnabled: Boolean): Boolean =
    inApp || !systemAnimatorsEnabled

/** Transition duration; zero collapses an animation to a snap under reduce motion. */
internal fun motionDuration(reduceMotion: Boolean, millis: Int): Int =
    if (reduceMotion) 0 else millis
