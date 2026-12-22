package com.enclave.app.ui

import uniffi.core_api.Folder

/**
 * Depth-first ordering for the folder drawer/chips. Children sort by name per
 * level; unknown parents become roots and cycles are bounded by `seen`.
 */
fun folderTreeOrder(folders: List<Folder>): List<Pair<Folder, Int>> {
    val ids = folders.map { it.id }.toSet()
    val children = HashMap<String?, MutableList<Folder>>()
    for (folder in folders) {
        val parent = folder.parentId?.takeIf { it in ids }
        children.getOrPut(parent) { mutableListOf() }.add(folder)
    }
    for (entries in children.values) {
        entries.sortWith(compareBy({ it.name.lowercase() }, { it.name }))
    }
    val out = ArrayList<Pair<Folder, Int>>()
    val seen = HashSet<String>()
    fun walk(parent: String?, depth: Int) {
        val entries = children[parent] ?: return
        for (folder in entries) {
            if (!seen.add(folder.id)) continue
            out.add(folder to depth)
            walk(folder.id, depth + 1)
        }
    }
    walk(null, 0)
    for (folder in folders) {
        if (seen.add(folder.id)) {
            out.add(folder to 0)
            walk(folder.id, 1)
        }
    }
    return out
}

/** Slash-joined folder path from the top-level ancestor to [id]. */
fun folderPath(folders: List<Folder>, id: String): String {
    val parts = ArrayList<String>()
    val seen = HashSet<String>()
    var cursor: String? = id
    while (cursor != null && seen.add(cursor)) {
        val folder = folders.firstOrNull { it.id == cursor } ?: break
        parts.add(folder.name)
        cursor = folder.parentId
    }
    parts.reverse()
    return if (parts.isEmpty()) "Folder" else parts.joinToString(" / ")
}

/** Valid destinations for moving [folder]: Top level plus non-descendant folders. */
fun folderMoveTargets(folders: List<Folder>, folder: Folder): List<Pair<String?, String>> {
    val blocked = HashSet<String>()
    blocked.add(folder.id)
    var changed = true
    while (changed) {
        changed = false
        for (candidate in folders) {
            val parent = candidate.parentId ?: continue
            if (parent in blocked && blocked.add(candidate.id)) changed = true
        }
    }
    val targets = ArrayList<Pair<String?, String>>()
    targets.add(null to "Top level")
    for ((candidate, depth) in folderTreeOrder(folders)) {
        if (candidate.id in blocked) continue
        targets.add(candidate.id to "  ".repeat(depth) + candidate.name)
    }
    return targets
}
