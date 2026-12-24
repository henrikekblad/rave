package se.sensnology.rave.core

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import se.sensnology.rave.core.NotificationActions.MailAction
import se.sensnology.rave.core.NotificationActions.MailButton
import se.sensnology.rave.core.NotificationActions.MailRef
import se.sensnology.rave.core.NotificationActions.MailRefs
import se.sensnology.rave.core.NotificationActions.Outcome

class NotificationActionsTest {
    @Test
    fun theMailNotificationAddsUpTheMailsItsButtonsActOn() {
        val one = MailRefs.add(null, "INBOX", listOf(7L))
        assertEquals(MailRef("INBOX", 7), one.single)
        assertTrue(one.actionable)
        val two = MailRefs.add(one, "Work/Clients", listOf(12L, 11L))
        assertEquals(listOf(MailRef("Work/Clients", 12), MailRef("Work/Clients", 11), MailRef("INBOX", 7)), two.refs)
        assertNull("several: no Archive, Delete or Reply", two.single)
        assertEquals(mapOf("Work/Clients" to listOf(12L, 11L), "INBOX" to listOf(7L)), two.byFolder())
        // Kept in the notification's extras and read back.
        assertEquals(two, MailRefs.decode(two.encode(), true))
        // The same push again (shown twice) does not count twice.
        assertEquals(3, MailRefs.add(two, "INBOX", listOf(7L)).refs.size)
        // Nothing showing: afresh.
        assertEquals(listOf(MailRef("INBOX", 9)), MailRefs.add(null, "INBOX", listOf(9L)).refs)
    }

    @Test
    fun aPushWithoutItsMailsLeavesTheNotificationWithoutButtons() {
        val old = MailRefs.add(null, null, null)
        assertFalse(old.actionable)
        val then = MailRefs.add(old, "INBOX", listOf(3L))
        assertFalse("one mail of two unknown: Mark as read would leave it unread", then.actionable)
        assertNull(then.single)
        assertFalse(MailRefs.add(MailRefs.add(null, "INBOX", listOf(3L)), "INBOX", emptyList()).actionable)
        // Too many to keep: not all of them.
        val many = MailRefs.add(null, "INBOX", (1L..5L).toList(), max = 3)
        assertEquals(3, many.refs.size)
        assertFalse(many.complete)
    }

    @Test
    fun brokenRefsAreDropped() {
        val refs = MailRefs.decode(arrayOf("5\tINBOX", "x\tINBOX", "\tINBOX", "6\t", "0\tINBOX", "4294967296\tINBOX", "8\tA\tB"), true)
        assertEquals(listOf(MailRef("INBOX", 5), MailRef("A\tB", 8)), refs.refs)
        assertEquals(MailRefs.NONE, MailRefs.decode(null, true))
    }

    @Test
    fun chatRoomsAndTasksComeFromTheHash() {
        assertEquals("!fam:example.org", NotificationActions.chatRoom("#/chat/!fam%3Aexample.org"))
        assertEquals("!fam:example.org", NotificationActions.chatRoom("#/chat/!fam:example.org"))
        assertNull(NotificationActions.chatRoom("#/chat"))
        assertNull(NotificationActions.chatRoom("#/chat/%40anna%3Aexample.org"))
        assertNull(NotificationActions.chatRoom("#/mail/INBOX"))
        assertEquals("abc-1", NotificationActions.task("#/tasks/3/abc-1"))
        assertEquals("t:1", NotificationActions.task("#/tasks/3/t%3A1"))
        assertNull(NotificationActions.task("#/tasks/3/a%20b"))
        assertNull(NotificationActions.task("#/tasks/3"))
        assertNull(NotificationActions.task("#/calendar"))
    }

    private fun payload(kind: String?, hash: String, start: String? = null) =
        PushPayload(title = "t", body = "b", tag = "x", hash = hash, kind = kind, start = start, location = null)

    @Test
    fun remindersSnoozeAndTasksAreDone() {
        val event = payload("reminder", "#/calendar", start = "2026-12-23T10:00:00Z")
        assertTrue(NotificationActions.isSnoozable(event))
        assertFalse(NotificationActions.isTask(event))
        val taskReminder = payload("reminder", "#/tasks/3/t1", start = "2026-12-23T10:00:00Z")
        assertFalse(NotificationActions.isSnoozable(taskReminder))
        assertTrue(NotificationActions.isTask(taskReminder))
        assertTrue(NotificationActions.isTask(payload("task", "#/tasks/3/t1")))
        assertFalse("a board's changes", NotificationActions.isTask(payload("task", "#/tasks/3")))
        assertFalse("and N more", NotificationActions.isSnoozable(payload("reminder", "#/calendar")))
        assertFalse(NotificationActions.isTask(payload(null, "#/tasks/3/t1")))
    }

    @Test
    fun theAccountKeyIsTheServers() {
        // web_push::short_key(hash_email("alice@example.com")): SHA-256 of the login's SHA-256 in hex.
        val key = NotificationActions.accountKey("alice@example.com")
        assertEquals("39b74a37f3", key)
        assertEquals(key, NotificationActions.accountKey("alice@example.com"))
        assertTrue(key != NotificationActions.accountKey("bob@example.com"))
    }

    @Test
    fun theActionIsDoneAsTheAccountThePushIsFor() {
        val alice = NotificationActions.accountKey("alice@example.com")
        val accounts = """{"accounts":[{"id":"a1","email":"bob@example.com"},{"id":"a2","email":"alice@example.com"},{"id":"g","email":"guest@example.com","external":true}]}"""
        assertEquals("a2", NotificationActions.pickAccount(accounts, alice))
        assertNull("not signed in as that account", NotificationActions.pickAccount(accounts, NotificationActions.accountKey("carol@example.com")))
        assertNull("several and no key: not guessed", NotificationActions.pickAccount(accounts, null))
        assertEquals("a1", NotificationActions.pickAccount("""{"accounts":[{"id":"a1","email":"bob@example.com"}]}""", null))
        assertNull(NotificationActions.pickAccount("""{"accounts":[],"browserSessionExpired":true}""", alice))
        assertNull(NotificationActions.pickAccount("<html>", alice))
        assertNull(NotificationActions.pickAccount(null, alice))
    }

    @Test
    fun answersSayWhetherItWasDoneOrTheSessionIsGone() {
        assertEquals(Outcome.DONE, NotificationActions.outcome(200, "{}"))
        assertEquals(Outcome.SIGNED_OUT, NotificationActions.outcome(401, null))
        assertEquals(Outcome.SIGNED_OUT, NotificationActions.outcome(403, """{"error":{"code":"PASSWORD_CHANGE_REQUIRED"}}"""))
        assertEquals(Outcome.FAILED, NotificationActions.outcome(403, """{"error":{"code":"CSRF_REJECTED"}}"""))
        assertEquals(Outcome.FAILED, NotificationActions.outcome(503, null))
        assertEquals(Outcome.FAILED, NotificationActions.outcome(-1, null))
    }

    @Test
    fun requestsAreTheServers() {
        val r = NotificationActions.mailAction(MailAction.TRASH, "INBOX", listOf(4L, 3L))
        assertEquals("/api/push/actions/mail", r.path)
        val b = JSONObject(r.body)
        assertEquals("trash", b.getString("action"))
        assertEquals("INBOX", b.getString("folder"))
        assertEquals(4L, b.getJSONArray("uids").getLong(0))
        val reply = JSONObject(NotificationActions.mailReply(MailRef("INBOX", 4294967295L), "Thanks!").body)
        assertEquals(4294967295L, reply.getLong("uid"))
        assertEquals("Thanks!", reply.getString("text"))
        val chat = NotificationActions.chatReply("!fam:example.org", "*on my way*")
        assertEquals("/api/chat/rooms/!fam%3Aexample.org/messages", chat.path)
        assertTrue("as typed, no Markdown", JSONObject(chat.body).getBoolean("plain"))
        assertEquals("/api/chat/rooms/!fam%3Aexample.org/read", NotificationActions.chatRead("!fam:example.org", "\$e1").path)
        assertEquals("\$e1", JSONObject(NotificationActions.chatRead("!r:x", "\$e1").body).getString("event_id"))
        val done = NotificationActions.taskDone("t 1")
        assertEquals("POST" to "/api/push/actions/task", done.method to done.path)
        assertEquals("t 1", JSONObject(done.body).getString("id"))
        assertEquals("a%C3%A5%2Fb", NotificationActions.pathSegment("aå/b"))
    }

    @Test
    fun repliesAreTrimmedAndCut() {
        assertEquals("Hi", NotificationActions.replyText("  Hi \n"))
        assertNull(NotificationActions.replyText("   "))
        assertNull(NotificationActions.replyText(null))
        assertEquals(NotificationActions.MAX_REPLY_CHARS, NotificationActions.replyText("x".repeat(20_000))!!.length)
    }

    @Test
    fun aSnoozedReminderComesBackAsItWas() {
        val json = """{"title":"Standup","body":"In 10 min","tag":"rav-cal-1","hash":"#/calendar","kind":"reminder","start":"2026-12-23T10:00:00Z","location":"Room 3","account":"0123456789"}"""
        val p = PushPayload.parse(json)!!
        assertEquals(p, PushPayload.parse(p.toJson()))
        val mail = PushPayload.parse("""{"title":"Ann – Hi","body":"Inbox","tag":"rav-INBOX","hash":"#/mail/INBOX/3","folder":"INBOX","uids":[3,2],"count":2,"unread":5}""")!!
        assertEquals(mail, PushPayload.parse(mail.toJson()))
        assertEquals(listOf(3L, 2L), mail.uids)
    }

    @Test
    fun actionFieldsAreCheckedWhenParsed() {
        val p = PushPayload.parse("""{"title":"t","body":"b","tag":"x","hash":"#/chat/!r:x","account":"NOT-A-KEY","folder":"a\u0007b","uids":[0,-1,"5",4294967296,6],"event":"no-dollar"}""")!!
        assertNull(p.account)
        assertNull(p.folder)
        assertEquals(listOf(6L), p.uids)
        assertNull(p.event)
        val ok = PushPayload.parse("""{"title":"t","body":"b","tag":"x","hash":"#/chat/!r:x","event":"${'$'}abc:example.org","uids":[]}""")!!
        assertEquals("\$abc:example.org", ok.event)
        assertNull("none listed", ok.uids)
    }

    @Test
    fun theMailButtonsAreTheUsersChoiceElseTheAppsOwn() {
        val (reply, read, archive, delete) = MailButton.entries
        // An older server sends no choice: Reply, Mark as read, Archive, Delete as before.
        assertEquals(listOf(reply, read, archive, delete), NotificationActions.mailButtons(null, single = true))
        assertEquals(listOf(read), NotificationActions.mailButtons(null, single = false))
        // The user's, in their order: Delete in Archive's place.
        assertEquals(listOf(reply, read, delete), NotificationActions.mailButtons(listOf("reply", "read", "delete"), single = true))
        assertEquals(listOf(delete, archive), NotificationActions.mailButtons(listOf("delete", "archive"), single = true))
        // Unknown ones and repeats dropped, three at most.
        assertEquals(listOf(delete, read, archive), NotificationActions.mailButtons(listOf("star", "delete", "read", "delete", "archive", "reply"), single = true))
        // Several mails: only Mark as read, if chosen.
        assertEquals(listOf(read), NotificationActions.mailButtons(listOf("delete", "read"), single = false))
        assertEquals(emptyList<MailButton>(), NotificationActions.mailButtons(listOf("reply", "delete"), single = false))
        assertEquals(emptyList<MailButton>(), NotificationActions.mailButtons(emptyList(), single = true))
    }

    @Test
    fun theChosenButtonsComeWithThePush() {
        val p = PushPayload.parse("""{"title":"Ann – Hi","body":"Inbox","tag":"rav-INBOX","hash":"#/mail/INBOX/3","folder":"INBOX","uids":[3],"mail_actions":["reply","delete",7,"read"]}""")!!
        assertEquals(listOf("reply", "delete", "read"), p.mailActions)
        assertEquals(p, PushPayload.parse(p.toJson()))
        assertNull("an older server", PushPayload.parse("""{"title":"t","body":"b","tag":"x","hash":"#/mail/INBOX/3"}""")!!.mailActions)
        assertEquals(emptyList<String>(), PushPayload.parse("""{"title":"t","body":"b","tag":"x","hash":"#/mail/INBOX/3","mail_actions":[]}""")!!.mailActions)
    }
}
