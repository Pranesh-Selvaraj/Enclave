package com.enclave.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenSecurityTest {
    @Test
    fun releaseBuildsBlockEverythingExceptOptedInNotes() {
        assertTrue(shouldBlockScreenshots("vault", allowNoteScreenshots = true, isDebug = false))
        assertTrue(shouldBlockScreenshots("note", allowNoteScreenshots = false, isDebug = false))
        assertFalse(shouldBlockScreenshots("note", allowNoteScreenshots = true, isDebug = false))
    }

    @Test
    fun debugBuildsStayCapturableForTheDevicePass() {
        assertFalse(shouldBlockScreenshots("vault", allowNoteScreenshots = false, isDebug = true))
        assertFalse(shouldBlockScreenshots("note", allowNoteScreenshots = false, isDebug = true))
    }
}
