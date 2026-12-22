package com.enclave.app.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HomeTipsTest {
    @Test
    fun showsOnlyForAnUnseenInstallWithNotesAndNoLoading() {
        assertTrue(shouldShowLongPressTip(seen = false, hasNotes = true, loading = false))
        assertFalse(shouldShowLongPressTip(seen = true, hasNotes = true, loading = false))
        assertFalse(shouldShowLongPressTip(seen = false, hasNotes = false, loading = false))
        assertFalse(shouldShowLongPressTip(seen = false, hasNotes = true, loading = true))
    }
}
