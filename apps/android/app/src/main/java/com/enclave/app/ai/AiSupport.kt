package com.enclave.app.ai

import org.json.JSONArray
import org.json.JSONObject
import java.util.Locale
import kotlin.math.min

const val AI_DEFAULT_URL = "http://127.0.0.1:11434/v1"
const val AI_DEFAULT_MODEL = "llama3.2"
const val AI_DEFAULT_EMBEDDING_MODEL = "nomic-embed-text"
const val AI_MAX_EMBED_CHARS = 6000
const val AI_MAX_CONTEXT_CHARS = 6000
const val AI_MAX_EXCERPT_CHARS = 1200
const val AI_MAX_CHUNKS = 6

const val AI_SETTING_ENABLED = "android_ai_enabled"
const val AI_SETTING_URL = "android_ai_url"
const val AI_SETTING_MODEL = "android_ai_model"
const val AI_SETTING_EMBEDDING_MODEL = "android_ai_embedding_model"
const val AI_SETTING_REMOTE_CONSENT = "android_ai_remote_consent"
const val AI_SETTING_API_KEY = "android_ai_api_key"

/** Opt-in AI provider configuration, stored in the vault's encrypted settings. */
data class AiConfig(
    val enabled: Boolean = false,
    val providerUrl: String = AI_DEFAULT_URL,
    val model: String = AI_DEFAULT_MODEL,
    val embeddingModel: String = AI_DEFAULT_EMBEDDING_MODEL,
    val remoteConsent: Boolean = false,
    val apiKey: String = "",
) {
    fun settingPairs(): List<Pair<String, String>> = listOf(
        AI_SETTING_ENABLED to enabled.toString(),
        AI_SETTING_URL to providerUrl.trim(),
        AI_SETTING_MODEL to model.trim(),
        AI_SETTING_EMBEDDING_MODEL to embeddingModel.trim(),
        AI_SETTING_REMOTE_CONSENT to remoteConsent.toString(),
        AI_SETTING_API_KEY to apiKey.trim(),
    )

    companion object {
        fun fromValues(get: (String) -> String?): AiConfig {
            fun text(key: String, fallback: String): String =
                get(key)?.trim()?.takeIf { it.isNotEmpty() } ?: fallback

            fun flag(key: String): Boolean = get(key)?.trim()?.equals("true", ignoreCase = true) == true

            return AiConfig(
                enabled = flag(AI_SETTING_ENABLED),
                providerUrl = text(AI_SETTING_URL, AI_DEFAULT_URL),
                model = text(AI_SETTING_MODEL, AI_DEFAULT_MODEL),
                embeddingModel = text(AI_SETTING_EMBEDDING_MODEL, AI_DEFAULT_EMBEDDING_MODEL),
                remoteConsent = flag(AI_SETTING_REMOTE_CONSENT),
                apiKey = get(AI_SETTING_API_KEY).orEmpty(),
            )
        }
    }
}

data class AiChunk(val docId: String, val title: String, val text: String)

data class AiCitation(val docId: String, val title: String, val snippet: String)

data class AiPrompt(val system: String, val user: String, val citations: List<AiCitation>)

sealed interface ToolDirective {
    data class Search(val query: String) : ToolDirective
    data object ListPages : ToolDirective
}

sealed interface SseLine {
    data class Delta(val text: String) : SseLine
    data object Done : SseLine
    data class Error(val message: String) : SseLine
    data object Ignore : SseLine
}

/** Pure AI helpers shared by the client and tests; no networking or vault access. */
object AiSupport {
    fun clipChars(text: String, max: Int): String {
        if (text.length <= max) return text
        return text.take(max) + "…"
    }

    fun endpoint(base: String, path: String): String =
        base.trim().trimEnd('/') + "/" + path.trimStart('/')

    fun urlHost(url: String): String? {
        val rest = when {
            url.startsWith("http://") -> url.removePrefix("http://")
            url.startsWith("https://") -> url.removePrefix("https://")
            else -> return null
        }
        val authority = rest.takeWhile { it != '/' && it != '?' && it != '#' }
        val hostPort = authority.substringAfterLast('@')
        if (hostPort.startsWith("[")) {
            val end = hostPort.indexOf(']')
            return if (end < 0) null else hostPort.substring(0, end + 1)
        }
        return hostPort.substringBefore(':').ifEmpty { null }
    }

    fun isLoopbackHost(host: String): Boolean {
        val normalized = host.trim().trim('[', ']').lowercase(Locale.ROOT)
        return normalized == "localhost" || normalized == "127.0.0.1" || normalized == "::1"
    }

    fun validateUrl(url: String): String? {
        val trimmed = url.trim()
        if (trimmed.isEmpty() || trimmed.length > 2048) return "AI provider URL is empty or too long."
        if (!trimmed.startsWith("http://") && !trimmed.startsWith("https://")) {
            return "AI provider URL must start with http:// or https://."
        }
        if (trimmed.any { it.isWhitespace() || it.isISOControl() }) {
            return "AI provider URL contains whitespace or control characters."
        }
        if (urlHost(trimmed) == null) return "AI provider URL has no host."
        return null
    }

    /** Errors that block using the provider for a request. */
    fun validateForUse(config: AiConfig): String? {
        if (!config.enabled) return "AI is off. Enable it first."
        validateUrl(config.providerUrl)?.let { return it }
        val host = urlHost(config.providerUrl) ?: return "AI provider URL has no host."
        if (!isLoopbackHost(host) && !config.remoteConsent) {
            return "Remote AI provider “$host” requires explicit consent in AI settings."
        }
        return null
    }

    /** Errors that block saving the settings form. */
    fun validateForSave(config: AiConfig): String? {
        validateUrl(config.providerUrl)?.let { return it }
        if (config.model.trim().length > 200) return "Chat model name is too long."
        if (config.embeddingModel.trim().length > 200) return "Embedding model name is too long."
        if (config.apiKey.length > 4096) return "API key is too long."
        return null
    }

    private fun errorMessage(root: JSONObject): String? =
        root.optJSONObject("error")?.optString("message")?.takeIf { it.isNotBlank() }

    fun parseModels(body: String): List<String> {
        val root = try {
            JSONObject(body)
        } catch (_: Exception) {
            throw IllegalArgumentException("AI provider returned an invalid models response.")
        }
        errorMessage(root)?.let { throw IllegalArgumentException("AI provider error: $it") }
        val data = root.optJSONArray("data")
            ?: throw IllegalArgumentException("AI provider returned no model list.")
        val models = LinkedHashSet<String>()
        for (index in 0 until data.length()) {
            val id = data.optJSONObject(index)?.optString("id")?.trim().orEmpty()
            if (id.isEmpty() || id.length > 200) continue
            models.add(id)
            if (models.size >= 500) break
        }
        if (models.isEmpty()) throw IllegalArgumentException("AI provider returned no models.")
        return models.sortedWith { a, b ->
            val folded = a.lowercase(Locale.ROOT).compareTo(b.lowercase(Locale.ROOT))
            if (folded != 0) folded else a.compareTo(b)
        }
    }

    fun parseEmbeddings(body: String, expected: Int): List<List<Double>> {
        if (expected <= 0) return emptyList()
        val root = try {
            JSONObject(body)
        } catch (_: Exception) {
            throw IllegalArgumentException("AI provider returned an invalid embeddings response.")
        }
        errorMessage(root)?.let { throw IllegalArgumentException("AI provider error: $it") }
        val items = root.optJSONArray("data")
            ?: throw IllegalArgumentException("AI provider returned no embeddings data.")
        val out = arrayOfNulls<List<Double>>(expected)
        for (i in 0 until items.length()) {
            val item = items.optJSONObject(i) ?: continue
            val index = if (item.has("index")) item.optInt("index", 0) else 0
            if (index !in 0 until expected) {
                throw IllegalArgumentException("AI provider returned an out-of-range embedding index.")
            }
            val vectorJson = item.optJSONArray("embedding")
                ?: throw IllegalArgumentException("AI provider returned a malformed embedding.")
            if (vectorJson.length() == 0 || vectorJson.length() > 8192) {
                throw IllegalArgumentException("AI provider returned an embedding with an invalid size.")
            }
            val vector = ArrayList<Double>(vectorJson.length())
            for (j in 0 until vectorJson.length()) {
                val number = vectorJson.opt(j) as? Number
                    ?: throw IllegalArgumentException("AI provider returned a non-numeric embedding value.")
                val value = number.toDouble()
                if (!value.isFinite()) {
                    throw IllegalArgumentException("AI provider returned a non-numeric embedding value.")
                }
                vector.add(value)
            }
            out[index] = vector
        }
        return out.map { vector ->
            vector ?: throw IllegalArgumentException("AI provider returned fewer embeddings than requested.")
        }
    }

    fun parseChatBody(body: String): String {
        val root = try {
            JSONObject(body)
        } catch (_: Exception) {
            throw IllegalArgumentException("AI provider returned an invalid chat response.")
        }
        errorMessage(root)?.let { throw IllegalArgumentException("AI provider error: $it") }
        val content = root.optJSONArray("choices")
            ?.optJSONObject(0)
            ?.optJSONObject("message")
            ?.optString("content")
            .orEmpty()
        if (content.isEmpty()) {
            throw IllegalArgumentException("AI provider returned no message content.")
        }
        return content
    }

    fun parseSseLine(line: String): SseLine {
        val trimmed = line.trim()
        if (!trimmed.startsWith("data:")) return SseLine.Ignore
        val data = trimmed.removePrefix("data:").trim()
        if (data == "[DONE]") return SseLine.Done
        val root = try {
            JSONObject(data)
        } catch (_: Exception) {
            return SseLine.Ignore
        }
        errorMessage(root)?.let { return SseLine.Error(it) }
        val delta = root.optJSONArray("choices")
            ?.optJSONObject(0)
            ?.optJSONObject("delta")
            ?.optString("content")
            .orEmpty()
        if (delta.isNotEmpty()) return SseLine.Delta(delta)
        val message = root.optJSONArray("choices")
            ?.optJSONObject(0)
            ?.optJSONObject("message")
            ?.optString("content")
            .orEmpty()
        if (message.isNotEmpty()) return SseLine.Delta(message)
        return SseLine.Ignore
    }

    fun dedupeChunks(chunks: List<AiChunk>, max: Int): List<AiChunk> {
        val out = ArrayList<AiChunk>()
        for (chunk in chunks) {
            val text = chunk.text.trim()
            if (text.isEmpty()) continue
            if (out.any { it.docId == chunk.docId && it.text.trim() == text }) continue
            if (out.size >= max) break
            out.add(chunk.copy(text = text))
        }
        return out
    }

    /** Parse only a whole-reply allowlisted read-only vault tool directive. */
    fun parseToolDirective(reply: String): ToolDirective? {
        var trimmed = reply.trim().trim('`').trim()
        if (!trimmed.startsWith("TOOL:")) return null
        trimmed = trimmed.removePrefix("TOOL:").trim()
        if (trimmed == "list_pages()") return ToolDirective.ListPages
        if (!trimmed.startsWith("search(") || !trimmed.endsWith(")")) return null
        val inside = trimmed.removePrefix("search(").removeSuffix(")").trim()
        if (inside.length < 2) return null
        val quote = inside.first()
        if (quote != '"' && quote != '\'') return null
        if (inside.length < 2 || inside.last() != quote) return null
        val query = inside.substring(1, inside.length - 1).trim()
        if (query.isEmpty() || query.length > 200) return null
        return ToolDirective.Search(query)
    }

    fun buildPrompt(question: String, chunks: List<AiChunk>, pageTitles: List<String>): AiPrompt {
        val system = StringBuilder(
            "You are Enclave's private assistant. Answer the user's question using only the vault " +
                "excerpts provided below. Cite every excerpt you use with its number in brackets, " +
                "like [1]. If the excerpts do not contain the answer, say so plainly instead of guessing. " +
                "You may request a read-only vault tool by replying with exactly " +
                "`TOOL: search(\"query\")` or `TOOL: list_pages()` and nothing else; never claim " +
                "to have used other tools, files, the shell or the network.",
        )
        if (pageTitles.isNotEmpty()) {
            system.append("\n\nPage titles in this vault: ")
            system.append(pageTitles.take(60).joinToString(" · "))
        }
        val context = StringBuilder()
        val citations = ArrayList<AiCitation>()
        for (chunk in chunks) {
            if (citations.size >= AI_MAX_CHUNKS) break
            val text = chunk.text.trim()
            if (text.isEmpty()) continue
            val excerpt = clipChars(text, AI_MAX_EXCERPT_CHARS)
            val entry = "[${citations.size + 1}] ${chunk.title}\n$excerpt\n\n"
            if (context.length + entry.length > AI_MAX_CONTEXT_CHARS) break
            context.append(entry)
            citations.add(AiCitation(chunk.docId, chunk.title, clipChars(text, 140)))
        }
        if (context.isEmpty()) {
            system.append("\n\nNo matching vault excerpts were found for this question.")
        } else {
            system.append("\n\nVault excerpts:\n")
            system.append(context.toString().trimEnd())
        }
        return AiPrompt(system.toString(), question.trim(), citations)
    }
}
