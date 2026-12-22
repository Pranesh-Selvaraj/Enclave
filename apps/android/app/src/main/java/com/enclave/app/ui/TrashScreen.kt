package com.enclave.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.enclave.app.WidgetCacheBridge
import com.enclave.app.core.Core
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.core_api.Document

/** Title for the permanent-delete confirmation dialog. */
internal fun permanentDeleteTitle(title: String): String =
    "Delete “${title.ifBlank { "Untitled note" }}” permanently?"

/**
 * Trash: archived pages are kept until the user restores them or confirms a
 * permanent delete. Restoring clears the archive flag and brings the page
 * back to the home list; permanent deletion removes the blocks/embeddings and
 * leaves the document row as a tombstone so sync deletes it on other devices.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TrashScreen(onBack: () -> Unit) {
    val scope = rememberCoroutineScope()
    var pages by remember { mutableStateOf<List<Document>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var pendingDelete by remember { mutableStateOf<Document?>(null) }

    suspend fun reload() {
        val result = withContext(Dispatchers.IO) {
            runCatching { Core.ffi.listArchivedDocuments() }
        }
        result
            .onSuccess {
                pages = it
                error = null
            }
            .onFailure { error = "Could not load Trash: ${it.message}" }
    }

    LaunchedEffect(Unit) { reload() }
    BackHandler(onBack = onBack)

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            TopAppBar(
                title = { Text("Trash") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(
                    containerColor = MaterialTheme.colorScheme.background,
                ),
            )
        },
    ) { padding ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(20.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item {
                Surface(
                    color = MaterialTheme.colorScheme.surface,
                    shape = RoundedCornerShape(16.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        "Pages stay in Trash until you restore them or delete them permanently. " +
                            "Permanent delete removes the page's blocks from this vault and leaves a sync tombstone, " +
                            "so other synced devices delete it too.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(14.dp),
                    )
                }
            }
            error?.let { message ->
                item {
                    Text(
                        message,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
            val loaded = pages
            if (loaded == null) {
                item { LinearProgressIndicator(Modifier.fillMaxWidth()) }
            } else if (loaded.isEmpty()) {
                item {
                    Text(
                        "Trash is empty.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            } else {
                items(loaded, key = { it.id }) { doc ->
                    TrashRow(
                        doc = doc,
                        onRestore = {
                            scope.launch {
                                val restored = withContext(Dispatchers.IO) {
                                    runCatching { Core.ffi.restoreDocument(doc.id) }
                                }
                                if (restored.isSuccess) {
                                    NotesCache.clear()
                                    WidgetCacheBridge.requestRefresh()
                                    reload()
                                } else {
                                    error = "Could not restore: ${restored.exceptionOrNull()?.message}"
                                }
                            }
                        },
                        onDelete = { pendingDelete = doc },
                    )
                }
            }
        }
    }

    pendingDelete?.let { doc ->
        AlertDialog(
            onDismissRequest = { pendingDelete = null },
            title = { Text(permanentDeleteTitle(doc.title)) },
            text = {
                Text(
                    "Its blocks and search rows are removed from this vault, and a sync tombstone tells other devices to delete it. This cannot be undone.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        pendingDelete = null
                        scope.launch {
                            val deleted = withContext(Dispatchers.IO) {
                                runCatching { Core.ffi.deleteDocument(doc.id) }
                            }
                            if (deleted.isSuccess) {
                                NotesCache.clear()
                                WidgetCacheBridge.requestRefresh()
                                reload()
                            } else {
                                error = "Could not delete: ${deleted.exceptionOrNull()?.message}"
                            }
                        }
                    },
                ) {
                    Text("Delete permanently", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { pendingDelete = null }) { Text("Cancel") }
            },
        )
    }
}

@Composable
private fun TrashRow(doc: Document, onRestore: () -> Unit, onDelete: () -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.surface,
        shape = RoundedCornerShape(16.dp),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 6.dp)) {
            Text(
                doc.title.ifBlank { "Untitled note" },
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Medium,
                maxLines = 2,
            )
            Text(
                "Moved to Trash ${timeAgo(doc.updatedAt)}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = onRestore) { Text("Restore") }
                TextButton(onClick = onDelete) {
                    Text("Delete permanently", color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
}
