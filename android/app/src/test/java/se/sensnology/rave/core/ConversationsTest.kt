package se.sensnology.rave.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ConversationsTest {
    private fun mail(conversation: Boolean = true, sender: String? = "Anna", senderKey: String? = "0123456789") = PushPayload(
        title = "Anna – Lunch?",
        body = "Inbox",
        tag = "rav-INBOX",
        hash = "#/mail/INBOX/7",
        kind = null,
        start = null,
        location = null,
        sender = sender,
        senderKey = senderKey,
        conversation = conversation,
    )

    @Test
    fun idsComeFromTheServersKeysOnly() {
        assertEquals("chat-0123456789", Conversations.chatId("0123456789"))
        assertEquals("mail-abcdef0123", Conversations.mailId("abcdef0123"))
        assertNull(Conversations.chatId(null))
        assertNull(Conversations.chatId("anna@example.com"))
        assertNull(Conversations.mailId("ABCDEF0123"))
        assertTrue(Conversations.isConversation("chat-0123456789"))
        assertTrue(Conversations.isConversation("mail-0123456789"))
        assertFalse(Conversations.isConversation("scan-preset-private"))
        assertFalse(Conversations.isConversation("chat-"))
        assertFalse(Conversations.isConversation(null))
    }

    @Test
    fun theShortKeyIsTheServers() {
        // web_push::short_key("!fam:example.org"): the first 5 bytes of its SHA-256.
        assertEquals("4ee80681ff", Conversations.shortKey("!fam:example.org"))
        assertEquals(10, Conversations.shortKey("anna@example.com").length)
    }

    @Test
    fun aChatHashNamesItsRoomsShortcut() {
        assertEquals("!fam:example.org", Conversations.roomOf("#/chat/!fam%3Aexample.org"))
        assertEquals("!fam:example.org", Conversations.roomOf("#/chat/%21fam%3Aexample.org/thread/x"))
        assertEquals("chat-4ee80681ff", Conversations.chatIdOfHash("#/chat/!fam%3Aexample.org"))
        assertNull(Conversations.roomOf("#/chat"))
        assertNull(Conversations.roomOf("#/chat/"))
        assertNull(Conversations.roomOf("#/mail/INBOX/7"))
        assertNull(Conversations.roomOf("#/chat/not-a-room"))
        assertNull(Conversations.roomOf(null))
    }

    @Test
    fun conversationsKeepWithinTheLaunchersLimit() {
        // 15 per activity, 2 static, 3 scan folders: 10 left, of which at most MAX.
        assertEquals(Conversations.MAX, Conversations.budget(15, 3))
        assertEquals(4, Conversations.budget(15, 9))
        assertEquals("one at least, even when full", 1, Conversations.budget(15, 12))
        assertEquals(1, Conversations.budget(4, 5))
    }

    @Test
    fun theLeastRecentlyChangedGoFirst() {
        val existing = mapOf("chat-a" to 30L, "chat-b" to 10L, "mail-c" to 20L)
        assertEquals(emptyList<String>(), Conversations.toRemove(existing, "chat-d", 4))
        assertEquals(listOf("chat-b"), Conversations.toRemove(existing, "chat-d", 3))
        assertEquals(listOf("mail-c", "chat-b"), Conversations.toRemove(existing, "chat-d", 2))
        // The one pushed again does not count against itself.
        assertEquals(listOf("chat-b"), Conversations.toRemove(existing, "chat-a", 2))
        assertEquals(listOf("chat-a", "mail-c", "chat-b"), Conversations.toRemove(existing, "chat-d", 0))
        assertEquals(listOf("chat-b"), Conversations.overflow(existing, 2))
        assertEquals(emptyList<String>(), Conversations.overflow(existing, 5))
        assertEquals(listOf("chat-a", "mail-c", "chat-b"), Conversations.overflow(existing, -1))
    }

    @Test
    fun mailIsAConversationOnlyForOneMailFromAContactWithItsPhoto() {
        assertTrue(Conversations.mailAsConversation(mail(), stacked = false, hasPicture = true))
        assertFalse(Conversations.mailAsConversation(mail(), stacked = true, hasPicture = true))
        assertFalse(Conversations.mailAsConversation(mail(), stacked = false, hasPicture = false))
        assertFalse(Conversations.mailAsConversation(mail(conversation = false), stacked = false, hasPicture = true))
        assertFalse(Conversations.mailAsConversation(mail(sender = null), stacked = false, hasPicture = true))
        assertFalse(Conversations.mailAsConversation(mail(senderKey = null), stacked = false, hasPicture = true))
    }

    @Test
    fun theSubjectComesOutOfTheTitle() {
        assertEquals("Lunch?", Conversations.mailSubject("Anna – Lunch?", "Anna"))
        assertEquals("Bo – Lunch?", Conversations.mailSubject("Bo – Lunch?", "Anna"))
        assertEquals("Anna – ", Conversations.mailSubject("Anna – ", "Anna"))
        assertEquals("Lunch?", Conversations.mailSubject("Lunch?", null))
    }

    @Test
    fun drawnPicturesMatchTheWebApps() {
        assertEquals("A", Conversations.initial("anna", "!x:example.org"))
        assertEquals("Ö", Conversations.initial("  östen", ""))
        assertEquals("F", Conversations.initial("", "!fam:example.org"))
        assertEquals("?", Conversations.initial(null, "!:"))
        // lib/avatar.ts: hsl(222 45% 42%) and hsl(4 45% 42%).
        assertEquals(0xFF3B589B.toInt(), Conversations.color("!fam:example.org"))
        assertEquals(0xFF9B413B.toInt(), Conversations.color("Anna"))
        assertEquals(Conversations.color("anna"), Conversations.color("ANNA"))
    }

    @Test
    fun theFlagGoesThroughThePayload() {
        val p = PushPayload.parse("""{"title":"t","body":"b","conversation":true,"sender":"Anna","sender_key":"0123456789"}""")!!
        assertTrue(p.conversation)
        assertTrue(PushPayload.parse(p.toJson())!!.conversation)
        assertFalse(PushPayload.parse("""{"title":"t","body":"b"}""")!!.conversation)
    }
}
