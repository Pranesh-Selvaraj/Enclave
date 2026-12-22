package com.enclave.app.ui

import com.enclave.app.editor.CreateKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CreateDefaultTest {
    @Test
    fun unsetOrUnknownDefaultsToTheCreateMenu() {
        assertEquals(CreateDefault.STACK, CreateDefault.fromId(null))
        assertEquals(CreateDefault.STACK, CreateDefault.fromId("unknown"))
        assertNull(CreateDefault.STACK.kind)
    }

    @Test
    fun concreteDefaultsMapToTheBuiltInNoteKinds() {
        assertEquals(CreateKind.TEXT, CreateDefault.TEXT.kind)
        assertEquals(CreateKind.CHECKLIST, CreateDefault.CHECKLIST.kind)
        assertEquals(CreateDefault.TEXT, CreateDefault.fromId("text"))
        assertEquals(CreateDefault.CHECKLIST, CreateDefault.fromId("checklist"))
    }
}
