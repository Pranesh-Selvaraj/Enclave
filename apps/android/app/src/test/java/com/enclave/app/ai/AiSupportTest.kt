package com.enclave.app.ai

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AiSupportTest {
    @Test
    fun configDefaultsAreOffAndLocal() {
        val config = AiConfig.fromValues { null }
        assertFalse(config.enabled)
        assertEquals(AI_DEFAULT_URL, config.providerUrl)
        assertEquals(AI_DEFAULT_MODEL, config.model)
        assertNotNull(AiSupport.validateForUse(config))
        assertNull(AiSupport.validateForSave(config))

        val saved = AiConfig.fromValues { key ->
            when (key) {
                AI_SETTING_ENABLED -> "true"
                AI_SETTING_URL -> "   "
                AI_SETTING_MODEL -> "qwen"
                AI_SETTING_EMBEDDING_MODEL -> "bge"
                AI_SETTING_API_KEY -> "secret"
                else -> null
            }
        }
        assertTrue(saved.enabled)
        assertEquals(AI_DEFAULT_URL, saved.providerUrl)
        assertEquals("qwen", saved.model)
        assertEquals("bge", saved.embeddingModel)
        assertEquals("secret", saved.apiKey)
        val pairs = saved.settingPairs().toMap()
        assertEquals("true", pairs[AI_SETTING_ENABLED])
        assertEquals("qwen", pairs[AI_SETTING_MODEL])
    }

    @Test
    fun hostParsingAndRemoteConsent() {
        assertEquals("127.0.0.1", AiSupport.urlHost("http://127.0.0.1:11434/v1"))
        assertEquals("api.example.com", AiSupport.urlHost("https://user:pw@api.example.com/v1/"))
        assertEquals("[::1]", AiSupport.urlHost("http://[::1]:8080/v1"))
        assertNull(AiSupport.urlHost("ftp://example.com"))
        assertTrue(AiSupport.isLoopbackHost("localhost"))
        assertTrue(AiSupport.isLoopbackHost("[::1]"))
        assertFalse(AiSupport.isLoopbackHost("api.example.com"))

        var config = AiConfig(enabled = true, providerUrl = "https://api.example.com/v1")
        assertNotNull(AiSupport.validateForUse(config))
        config = config.copy(remoteConsent = true)
        assertNull(AiSupport.validateForUse(config))
        assertNotNull(AiSupport.validateForUse(config.copy(providerUrl = "javascript:alert(1)")))
        assertNotNull(AiSupport.validateForUse(config.copy(providerUrl = "http://ok.example.com/a b")))
        assertNotNull(AiSupport.validateForSave(config.copy(model = "x".repeat(201))))
    }

    @Test
    fun modelsParseSortedAndDeduped() {
        val models = AiSupport.parseModels(
            """{"data":[{"id":"zeta"},{"id":"Alpha"},{"id":"Alpha"},{"id":""},{"id":"beta"}]}""",
        )
        assertEquals(listOf("Alpha", "beta", "zeta"), models)
        assertTrue(runCatching { AiSupport.parseModels("""{"data":[]}""") }.isFailure)
        val error = runCatching { AiSupport.parseModels("""{"error":{"message":"bad key"}}""") }.exceptionOrNull()
        assertTrue(error?.message.orEmpty().contains("bad key"))
        assertTrue(runCatching { AiSupport.parseModels("not json") }.isFailure)
    }

    @Test
    fun embeddingsAndChatBodiesValidateStrictly() {
        val vectors = AiSupport.parseEmbeddings(
            """{"data":[{"index":1,"embedding":[3.0,4.0]},{"index":0,"embedding":[1.0,2.0]}]}""",
            2,
        )
        assertEquals(listOf(listOf(1.0, 2.0), listOf(3.0, 4.0)), vectors)
        assertTrue(
            runCatching {
                AiSupport.parseEmbeddings("""{"data":[{"index":0,"embedding":[1.0]}]}""", 2)
            }.isFailure,
        )
        assertTrue(
            runCatching {
                AiSupport.parseEmbeddings("""{"data":[{"index":0,"embedding":["x"]}]}""", 1)
            }.isFailure,
        )
        assertTrue(runCatching { AiSupport.parseEmbeddings("""{"data":[]}""", 1) }.isFailure)

        assertEquals("hi", AiSupport.parseChatBody("""{"choices":[{"message":{"content":"hi"}}]}"""))
        assertTrue(runCatching { AiSupport.parseChatBody("""{"choices":[]}""") }.isFailure)
        val error = runCatching { AiSupport.parseChatBody("""{"error":{"message":"nope"}}""") }
            .exceptionOrNull()
        assertEquals("AI provider error: nope", error?.message)
    }

    @Test
    fun sseLinesParseDeltasErrorsAndDone() {
        assertEquals(
            SseLine.Delta("Hel"),
            AiSupport.parseSseLine("""data: {"choices":[{"delta":{"content":"Hel"}}]}"""),
        )
        assertEquals(SseLine.Done, AiSupport.parseSseLine("data: [DONE]"))
        assertEquals(
            SseLine.Error("model missing"),
            AiSupport.parseSseLine("""data: {"error":{"message":"model missing"}}"""),
        )
        assertEquals(SseLine.Ignore, AiSupport.parseSseLine(": keep-alive"))
        assertEquals(SseLine.Ignore, AiSupport.parseSseLine("data: not json"))
        assertEquals(SseLine.Ignore, AiSupport.parseSseLine("""data: {"choices":[{"delta":{}}]}"""))
    }

    @Test
    fun toolDirectivesAreStrictlyAllowlisted() {
        assertEquals(
            ToolDirective.Search("alpha beta"),
            AiSupport.parseToolDirective("""TOOL: search("alpha beta")"""),
        )
        assertEquals(
            ToolDirective.ListPages,
            AiSupport.parseToolDirective("```\nTOOL: list_pages()\n```"),
        )
        assertEquals(
            ToolDirective.Search("alpha"),
            AiSupport.parseToolDirective("TOOL: search('alpha')"),
        )
        assertNull(AiSupport.parseToolDirective("TOOL: search()"))
        assertNull(AiSupport.parseToolDirective("""TOOL: shell("rm -rf /")"""))
        assertNull(AiSupport.parseToolDirective("""Here is `TOOL: search("x")` inline"""))
        assertNull(AiSupport.parseToolDirective("TOOL: list_pages(1)"))
    }

    @Test
    fun promptBuildsCitationsWithinBudget() {
        val chunks = listOf(
            AiChunk("d1", "Alpha", "alpha body"),
            AiChunk("d1", "Alpha", "alpha body"),
            AiChunk("d2", "Beta", "beta body"),
        )
        val deduped = AiSupport.dedupeChunks(chunks, 6)
        assertEquals(2, deduped.size)
        val prompt = AiSupport.buildPrompt("What is alpha?", deduped, listOf("Alpha", "Beta"))
        assertEquals("What is alpha?", prompt.user)
        assertTrue(prompt.system.contains("[1] Alpha"))
        assertTrue(prompt.system.contains("[2] Beta"))
        assertTrue(prompt.system.contains("Page titles in this vault: Alpha · Beta"))
        assertEquals(2, prompt.citations.size)
        assertEquals("d1", prompt.citations[0].docId)

        val empty = AiSupport.buildPrompt("Anything?", emptyList(), emptyList())
        assertTrue(empty.system.contains("No matching vault excerpts were found"))
        assertTrue(empty.citations.isEmpty())

        val many = (0..10).map { AiChunk("d$it", "Page $it", "x".repeat(2000)) }
        assertTrue(AiSupport.buildPrompt("q", many, emptyList()).citations.size <= AI_MAX_CHUNKS)
    }
}
