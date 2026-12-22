package com.enclave.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.enclave.app.ai.AI_MAX_EMBED_CHARS
import com.enclave.app.ai.AiChunk
import com.enclave.app.ai.AiCitation
import com.enclave.app.ai.AiClient
import com.enclave.app.ai.AiConfig
import com.enclave.app.ai.AiException
import com.enclave.app.ai.AiPrompt
import com.enclave.app.ai.AiSettings
import com.enclave.app.ai.AiSupport
import com.enclave.app.ai.ToolDirective
import com.enclave.app.core.Core
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.atomic.AtomicBoolean

private fun activeAiPages(): Map<String, String> =
    Core.ffi.listDocuments()
        .filter { !it.isArchived && it.deletedAt == null }
        .associate { doc ->
            doc.id to doc.title.trim().ifEmpty { "Untitled" }
        }

private fun retrieveAiChunks(
    config: AiConfig,
    question: String,
    active: Map<String, String>,
): List<AiChunk> {
    val chunks = ArrayList<AiChunk>()
    runCatching { Core.ffi.searchAll(question) }.getOrNull()
        ?.take(4)
        ?.forEach { hit ->
            active[hit.docId]?.let { title ->
                chunks.add(AiChunk(hit.docId, title, hit.blockContent))
            }
        }
    if (config.embeddingModel.trim().isNotEmpty()) {
        val query = runCatching { AiClient.embedTexts(config, listOf(question)).firstOrNull() }.getOrNull()
        if (query != null) {
            runCatching { Core.ffi.searchEmbeddings(query, 6u) }.getOrNull()?.forEach { embedding ->
                active[embedding.documentId]?.let { title ->
                    chunks.add(AiChunk(embedding.documentId, title, embedding.text))
                }
            }
        }
    }
    return AiSupport.dedupeChunks(chunks, 12)
}

/**
 * Ask with the same bounded read-only tool loop as desktop: the model may
 * return a whole-reply `TOOL: search("query")` or `TOOL: list_pages()`, the
 * app executes it locally and rebuilds the prompt with any new excerpts.
 */
private fun askAiWithTools(
    config: AiConfig,
    question: String,
    cancelled: () -> Boolean,
    onDelta: (String) -> Unit,
    onReset: () -> Unit,
    onSources: (List<AiCitation>) -> Unit,
): String {
    val active = activeAiPages()
    val titles = active.values.toList()
    var chunks = retrieveAiChunks(config, question, active).toMutableList()
    var prompt = AiSupport.buildPrompt(question, chunks, titles)
    onSources(prompt.citations)
    for (round in 0..3) {
        if (cancelled()) throw AiException("Stopped.")
        val reply = AiClient.chatStream(config, prompt.system, prompt.user, cancelled, onDelta)
        val tool = AiSupport.parseToolDirective(reply) ?: return reply
        if (round == 2) {
            throw AiException("The model requested too many vault tools without answering.")
        }
        onReset()
        when (tool) {
            is ToolDirective.Search -> {
                runCatching { Core.ffi.searchAll(tool.query) }.getOrNull()
                    ?.take(4)
                    ?.forEach { hit ->
                        active[hit.docId]?.let { title ->
                            chunks.add(AiChunk(hit.docId, title, hit.blockContent))
                        }
                    }
                chunks = AiSupport.dedupeChunks(chunks, 12).toMutableList()
            }
            ToolDirective.ListPages -> {
                // Page titles are already included in the rebuilt prompt.
            }
        }
        prompt = AiSupport.buildPrompt(question, chunks, titles)
        onSources(prompt.citations)
    }
    throw AiException("The model requested too many vault tools without answering.")
}

private data class IndexedItem(val docId: String, val blockId: String, val text: String)

private fun collectIndexItems(): Pair<List<IndexedItem>, Int> {
    val active = Core.ffi.listDocuments().filter { !it.isArchived && it.deletedAt == null }
    val items = active.mapNotNull { doc ->
        val blocks = runCatching { Core.ffi.getBlocks(doc.id) }.getOrNull() ?: return@mapNotNull null
        val block = blocks.firstOrNull { it.blockType == "doc" } ?: return@mapNotNull null
        val text = runCatching { Core.ffi.previewText(block.contentJson) }
            .getOrNull()
            ?.trim()
            ?.take(AI_MAX_EMBED_CHARS)
            .orEmpty()
        if (text.isBlank()) null else IndexedItem(doc.id, block.id, text)
    }
    return items to (active.size - items.size)
}

/**
 * Android AI surface: opt-in settings, encrypted-vault embedding index and an
 * Ask panel with citations. Inference runs against a user-configured
 * OpenAI-compatible endpoint; nothing is sent until AI is enabled and asked.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AiScreen(onBack: () -> Unit, onOpenNote: (String) -> Unit) {
    val scope = rememberCoroutineScope()
    var config by remember { mutableStateOf(AiConfig()) }
    var loaded by remember { mutableStateOf(false) }
    var models by remember { mutableStateOf(emptyList<String>()) }
    var modelsLoading by remember { mutableStateOf(false) }
    var chatMenu by remember { mutableStateOf(false) }
    var embeddingMenu by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var status by remember { mutableStateOf<String?>(null) }
    var indexing by remember { mutableStateOf(false) }
    var indexProgress by remember { mutableStateOf(0 to 0) }
    var question by remember { mutableStateOf("") }
    var answer by remember { mutableStateOf("") }
    var sources by remember { mutableStateOf(emptyList<AiCitation>()) }
    var asking by remember { mutableStateOf(false) }
    val cancelFlag = remember { AtomicBoolean(false) }

    LaunchedEffect(Unit) {
        config = withContext(Dispatchers.IO) {
            runCatching { AiSettings.load() }.getOrElse { AiConfig() }
        }
        loaded = true
    }

    val busy = indexing || asking
    val remoteHost = AiSupport.urlHost(config.providerUrl)
        ?.takeIf { !AiSupport.isLoopbackHost(it) }

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            TopAppBar(
                title = { Text("AI") },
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
        if (!loaded) {
            Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
            return@Scaffold
        }
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(PaddingValues(16.dp)),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Surface(
                color = MaterialTheme.colorScheme.surface,
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                "Opt-in AI",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                            )
                            Text(
                                "Off by default. Nothing leaves this device until you enable AI and ask a question.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Switch(
                            checked = config.enabled,
                            onCheckedChange = { config = config.copy(enabled = it) },
                        )
                    }
                    OutlinedTextField(
                        value = config.providerUrl,
                        onValueChange = { value ->
                            config = config.copy(providerUrl = value)
                            models = emptyList()
                        },
                        label = { Text("Provider URL (OpenAI-compatible)") },
                        supportingText = {
                            Text(
                                "Ollama http://127.0.0.1:11434/v1 · llama.cpp :8080/v1 · LM Studio :1234/v1",
                                style = MaterialTheme.typography.labelSmall,
                            )
                        },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = config.model,
                        onValueChange = { config = config.copy(model = it) },
                        label = { Text("Chat model") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = config.embeddingModel,
                        onValueChange = { config = config.copy(embeddingModel = it) },
                        label = { Text("Embedding model") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = config.apiKey,
                        onValueChange = { config = config.copy(apiKey = it) },
                        label = { Text("API key (optional)") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        supportingText = {
                            Text(
                                "Stored in this vault's encrypted settings and sent only as a Bearer token.",
                                style = MaterialTheme.typography.labelSmall,
                            )
                        },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (remoteHost != null) {
                        Row(verticalAlignment = Alignment.Top) {
                            Checkbox(
                                checked = config.remoteConsent,
                                onCheckedChange = { config = config.copy(remoteConsent = it) },
                            )
                            Text(
                                "I consent to sending my questions, retrieved vault excerpts and page titles to $remoteHost.",
                                style = MaterialTheme.typography.bodySmall,
                                modifier = Modifier.padding(top = 12.dp),
                            )
                        }
                    } else {
                        Text(
                            "Local provider (loopback only) — no remote consent needed.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Button(
                            onClick = {
                                val problem = AiSupport.validateForSave(config)
                                if (problem != null) {
                                    error = problem
                                } else {
                                    error = null
                                    scope.launch {
                                        runCatching {
                                            withContext(Dispatchers.IO) { AiSettings.save(config) }
                                        }.onSuccess {
                                            status = "AI settings saved."
                                        }.onFailure {
                                            error = it.message ?: "Could not save AI settings."
                                        }
                                    }
                                }
                            },
                        ) { Text("Save") }
                        TextButton(
                            enabled = !modelsLoading,
                            onClick = {
                                val problem = AiSupport.validateForUse(config)
                                if (problem != null) {
                                    error = problem
                                } else {
                                    error = null
                                    status = null
                                    modelsLoading = true
                                    scope.launch {
                                        runCatching {
                                            withContext(Dispatchers.IO) { AiClient.listModels(config) }
                                        }.onSuccess {
                                            models = it
                                            status = "${it.size} model(s) available."
                                        }.onFailure {
                                            models = emptyList()
                                            error = it.message ?: "Could not load models."
                                        }
                                        modelsLoading = false
                                    }
                                }
                            },
                        ) { Text(if (modelsLoading) "Loading models…" else "Load models") }
                    }
                    if (models.isNotEmpty()) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Box {
                                TextButton(onClick = { chatMenu = true }) { Text("Pick chat model") }
                                DropdownMenu(expanded = chatMenu, onDismissRequest = { chatMenu = false }) {
                                    models.forEach { model ->
                                        DropdownMenuItem(
                                            text = { Text(model) },
                                            onClick = {
                                                config = config.copy(model = model)
                                                chatMenu = false
                                            },
                                        )
                                    }
                                }
                            }
                            Box {
                                TextButton(onClick = { embeddingMenu = true }) { Text("Pick embedding model") }
                                DropdownMenu(
                                    expanded = embeddingMenu,
                                    onDismissRequest = { embeddingMenu = false },
                                ) {
                                    models.forEach { model ->
                                        DropdownMenuItem(
                                            text = { Text(model) },
                                            onClick = {
                                                config = config.copy(embeddingModel = model)
                                                embeddingMenu = false
                                            },
                                        )
                                    }
                                }
                            }
                        }
                    }
                    error?.let {
                        Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                    status?.let {
                        Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }

            Surface(
                color = MaterialTheme.colorScheme.surface,
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Vault index",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        "Embed active pages into the encrypted vault so questions can retrieve them.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            enabled = !asking && !indexing,
                            onClick = {
                                val problem = AiSupport.validateForUse(config)
                                if (problem != null) {
                                    error = problem
                                } else {
                                    error = null
                                    status = null
                                    answer = ""
                                    sources = emptyList()
                                    indexing = true
                                    indexProgress = 0 to 0
                                    cancelFlag.set(false)
                                    scope.launch {
                                        try {
                                            val (items, skipped) = withContext(Dispatchers.IO) { collectIndexItems() }
                                            val total = items.size
                                            var indexed = 0
                                            indexProgress = 0 to total
                                            for (batch in items.chunked(8)) {
                                                if (cancelFlag.get()) break
                                                val texts = batch.map { it.text }
                                                val vectors = withContext(Dispatchers.IO) {
                                                    AiClient.embedTexts(config, texts)
                                                }
                                                withContext(Dispatchers.IO) {
                                                    for (index in batch.indices) {
                                                        val item = batch[index]
                                                        Core.ffi.upsertEmbedding(
                                                            item.blockId,
                                                            item.docId,
                                                            item.text,
                                                            vectors[index],
                                                        )
                                                    }
                                                }
                                                indexed += batch.size
                                                indexProgress = indexed to total
                                            }
                                            status = if (cancelFlag.get()) {
                                                "Indexing stopped after $indexed page(s)."
                                            } else {
                                                "Indexed $indexed page(s); skipped $skipped empty page(s). " +
                                                    "Embeddings are stored in the encrypted vault."
                                            }
                                        } catch (failure: Exception) {
                                            error = failure.message ?: "Indexing failed."
                                        } finally {
                                            indexing = false
                                        }
                                    }
                                }
                            },
                        ) { Text(if (indexing) "Indexing…" else "Build index") }
                        if (busy) {
                            TextButton(onClick = { cancelFlag.set(true) }) { Text("Stop") }
                        }
                    }
                    if (indexing) {
                        val (done, total) = indexProgress
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                        Text(
                            if (total == 0) "Preparing pages…" else "Indexing $done / $total pages…",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            Surface(
                color = MaterialTheme.colorScheme.surface,
                shape = RoundedCornerShape(16.dp),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Ask AI",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    OutlinedTextField(
                        value = question,
                        onValueChange = { question = it },
                        label = { Text("Question about your vault") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            enabled = !busy && question.trim().isNotEmpty(),
                            onClick = {
                                val problem = AiSupport.validateForUse(config)
                                if (problem != null) {
                                    error = problem
                                } else {
                                    error = null
                                    status = null
                                    answer = ""
                                    sources = emptyList()
                                    asking = true
                                    cancelFlag.set(false)
                                    val promptQuestion = question.trim()
                                    scope.launch {
                                        try {
                                            val pending = StringBuilder()
                                            val result = withContext(Dispatchers.IO) {
                                                askAiWithTools(
                                                    config = config,
                                                    question = promptQuestion,
                                                    cancelled = { cancelFlag.get() },
                                                    onDelta = { delta ->
                                                        synchronized(pending) {
                                                            pending.append(delta)
                                                            val snapshot = pending.toString()
                                                            scope.launch { answer = snapshot }
                                                        }
                                                    },
                                                    onReset = {
                                                        synchronized(pending) { pending.clear() }
                                                        scope.launch { answer = "" }
                                                    },
                                                    onSources = { citations ->
                                                        scope.launch { sources = citations }
                                                    },
                                                )
                                            }
                                            answer = result
                                        } catch (failure: Exception) {
                                            if (failure.message == "Stopped.") {
                                                status = "Stopped."
                                            } else {
                                                error = failure.message ?: "AI request failed."
                                            }
                                        } finally {
                                            asking = false
                                        }
                                    }
                                }
                            },
                        ) { Text("Ask") }
                        if (asking) {
                            TextButton(onClick = { cancelFlag.set(true) }) { Text("Stop") }
                        }
                        if (asking) {
                            Text(
                                "Thinking…",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                    if (answer.isNotEmpty()) {
                        Text(answer, style = MaterialTheme.typography.bodyMedium)
                    }
                    if (sources.isNotEmpty()) {
                        Text(
                            "SOURCES",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        sources.forEachIndexed { index, source ->
                            TextButton(onClick = { onOpenNote(source.docId) }) {
                                Text("[${index + 1}] ${source.title}")
                            }
                            Text(
                                source.snippet,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
        }
    }
}
