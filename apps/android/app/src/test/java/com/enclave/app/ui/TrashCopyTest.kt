package com.enclave.app.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class TrashCopyTest {
    @Test
    fun permanentDeleteConfirmationNamesThePageOrFallsBack() {
        assertEquals("Delete “Budget” permanently?", permanentDeleteTitle("Budget"))
        assertEquals("Delete “Untitled note” permanently?", permanentDeleteTitle("  "))
    }
}
