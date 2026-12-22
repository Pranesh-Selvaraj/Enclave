package com.enclave.app.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class NotesPrefsTest {
    @Test
    fun rootKeysKeepTheirExistingNames() {
        assertEquals("android.notes_layout", NotesPrefs.layoutKey(null))
        assertEquals("android.notes_sort", NotesPrefs.sortKey(null))
    }

    @Test
    fun folderKeysAreNamespacedByFolderId() {
        assertEquals("android.notes_layout.folder-1", NotesPrefs.layoutKey("folder-1"))
        assertEquals("android.notes_sort.folder-1", NotesPrefs.sortKey("folder-1"))
        // Different folders never collide.
        assertEquals(false, NotesPrefs.layoutKey("a") == NotesPrefs.layoutKey("b"))
    }
}
