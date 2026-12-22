package com.enclave.app.ai

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.nio.charset.StandardCharsets

class AiException(message: String) : Exception(message)

/** OpenAI-compatible HTTP client used by the Android AI surface. */
object AiClient {
    private const val CONNECT_TIMEOUT_MS = 15_000
    private const val READ_TIMEOUT_MS = 120_000

    private fun errorMessage(status: Int, body: String): String {
        val detail = AiSupport.clipChars(body.trim().replace(Regex("\\s+"), " "), 240)
        return if (detail.isEmpty()) {
            "AI provider returned HTTP $status."
        } else {
            "AI provider returned HTTP $status: $detail"
        }
    }

    private fun open(
        url: String,
        apiKey: String,
        method: String = "GET",
        readTimeoutMs: Int = READ_TIMEOUT_MS,
    ): HttpURLConnection {
        val connection = URL(url).openConnection() as HttpURLConnection
        connection.requestMethod = method
        connection.connectTimeout = CONNECT_TIMEOUT_MS
        connection.readTimeout = readTimeoutMs
        val key = apiKey.trim()
        if (key.isNotEmpty()) connection.setRequestProperty("Authorization", "Bearer $key")
        return connection
    }

    private fun bodyText(connection: HttpURLConnection): String {
        val stream = if (connection.responseCode in 200..299) {
            connection.inputStream
        } else {
            connection.errorStream
        }
        return stream?.bufferedReader(StandardCharsets.UTF_8)?.use { it.readText() }.orEmpty()
    }

    private fun postJson(url: String, apiKey: String, payload: JSONObject): HttpURLConnection {
        val connection = open(url, apiKey, method = "POST")
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        val bytes = payload.toString().toByteArray(StandardCharsets.UTF_8)
        connection.setFixedLengthStreamingMode(bytes.size)
        connection.outputStream.use { it.write(bytes) }
        return connection
    }

    fun listModels(config: AiConfig): List<String> {
        AiSupport.validateForUse(config)?.let { throw AiException(it) }
        val connection = open(AiSupport.endpoint(config.providerUrl, "models"), config.apiKey)
        val status = connection.responseCode
        val text = bodyText(connection)
        connection.disconnect()
        if (status !in 200..299) throw AiException(errorMessage(status, text))
        return try {
            AiSupport.parseModels(text)
        } catch (error: IllegalArgumentException) {
            throw AiException(error.message ?: "AI provider returned no models.")
        }
    }

    fun embedTexts(config: AiConfig, texts: List<String>): List<List<Double>> {
        if (texts.isEmpty()) return emptyList()
        AiSupport.validateForUse(config)?.let { throw AiException(it) }
        if (config.embeddingModel.trim().isEmpty()) {
            throw AiException("Set an embedding model in AI settings to index the vault.")
        }
        val payload = JSONObject()
            .put("model", config.embeddingModel.trim())
            .put("input", JSONArray(texts))
        val connection = postJson(
            AiSupport.endpoint(config.providerUrl, "embeddings"),
            config.apiKey,
            payload,
        )
        val status = connection.responseCode
        val text = bodyText(connection)
        connection.disconnect()
        if (status !in 200..299) throw AiException(errorMessage(status, text))
        return try {
            AiSupport.parseEmbeddings(text, texts.size)
        } catch (error: IllegalArgumentException) {
            throw AiException(error.message ?: "AI provider returned an invalid embeddings response.")
        }
    }

    fun chatStream(
        config: AiConfig,
        system: String,
        user: String,
        cancelled: () -> Boolean,
        onDelta: (String) -> Unit,
    ): String {
        if (cancelled()) throw AiException("Stopped.")
        AiSupport.validateForUse(config)?.let { throw AiException(it) }
        if (config.model.trim().isEmpty()) throw AiException("Set a chat model in AI settings first.")
        val messages = JSONArray()
            .put(JSONObject().put("role", "system").put("content", system))
            .put(JSONObject().put("role", "user").put("content", user))
        val payload = JSONObject()
            .put("model", config.model.trim())
            .put("messages", messages)
            .put("stream", true)
            .put("temperature", 0.2)
        val connection = postJson(
            AiSupport.endpoint(config.providerUrl, "chat/completions"),
            config.apiKey,
            payload,
        )
        val status = connection.responseCode
        if (status !in 200..299) {
            val text = bodyText(connection)
            connection.disconnect()
            throw AiException(errorMessage(status, text))
        }
        val contentType = connection.contentType.orEmpty().lowercase()
        if (contentType.contains("text/event-stream")) {
            val full = StringBuilder()
            BufferedReader(InputStreamReader(connection.inputStream, StandardCharsets.UTF_8)).useLines { lines ->
                for (line in lines) {
                    if (cancelled()) {
                        connection.disconnect()
                        throw AiException("Stopped.")
                    }
                    when (val parsed = AiSupport.parseSseLine(line)) {
                        is SseLine.Delta -> {
                            full.append(parsed.text)
                            onDelta(parsed.text)
                        }
                        SseLine.Done -> break
                        is SseLine.Error -> throw AiException("AI provider error: ${parsed.message}")
                        SseLine.Ignore -> Unit
                    }
                }
            }
            connection.disconnect()
            if (full.isBlank()) throw AiException("AI provider returned an empty answer.")
            return full.toString()
        }
        val text = bodyText(connection)
        connection.disconnect()
        val full = try {
            AiSupport.parseChatBody(text)
        } catch (error: IllegalArgumentException) {
            throw AiException(error.message ?: "AI provider returned an invalid chat response.")
        }
        if (full.isBlank()) throw AiException("AI provider returned an empty answer.")
        onDelta(full)
        return full
    }

    suspend fun listModelsAsync(config: AiConfig): List<String> =
        withContext(Dispatchers.IO) { listModels(config) }
}
