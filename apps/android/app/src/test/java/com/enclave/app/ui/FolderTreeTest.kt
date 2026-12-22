package com.enclave.app.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.core_api.Folder

class FolderTreeTest {
    private fun folder(id: String, name: String, parent: String? = null) =
        Folder(id, name, "c", parent)

    @Test
    fun treeOrdersNestedFoldersAndKeepsCyclesFinite() {
        val folders = listOf(
            folder("root", "Projects"),
            folder("child-b", "beta", "root"),
            folder("child-a", "Alpha", "root"),
            folder("grand", "2026", "child-a"),
            folder("other", "Personal"),
        )
        val order = folderTreeOrder(folders).map { it.first.id to it.second }
        assertEquals(
            listOf(
                "other" to 0,
                "root" to 0,
                "child-a" to 1,
                "grand" to 2,
                "child-b" to 1,
            ),
            order,
        )
        assertEquals("Projects / Alpha / 2026", folderPath(folders, "grand"))
        assertEquals("Folder", folderPath(folders, "missing"))

        val cyclic = listOf(
            folder("a", "A", "b"),
            folder("b", "B", "a"),
            folder("c", "C", "missing"),
        )
        assertEquals(3, folderTreeOrder(cyclic).size)
        assertEquals("C", folderPath(cyclic, "c"))
    }

    @Test
    fun moveTargetsExcludeSelfAndDescendants() {
        val folders = listOf(
            folder("root", "Projects"),
            folder("child", "2026", "root"),
            folder("grand", "Q4", "child"),
            folder("other", "Personal"),
        )
        val targets = folderMoveTargets(folders, folders[0])
        assertEquals(listOf(null, "other"), targets.map { it.first })
        val labels = targets.map { it.second }
        assertFalse(labels.any { it.contains("Projects") })
        assertTrue(folderMoveTargets(folders, folders[3]).any { it.first == "root" })
    }
}
