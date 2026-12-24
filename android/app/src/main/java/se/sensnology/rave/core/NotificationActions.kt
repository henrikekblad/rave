package se.sensnology.rave.core

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.security.MessageDigest

/**
 * The buttons on the app's notifications (#170), what they act on and the requests they make,
 * without Android: [se.sensnology.rave.push.NotificationAction] runs them.
 * - Mail: the buttons the user chose ([mailButtons]): Mark as read on the mails the notification
 *   lists; with exactly one, also Archive, Delete (to the trash) and Reply. The server's
 *   `POST /api/push/actions/mail` and
 *   `/api/push/actions/reply` take the folder by name, as the push gives it.
 * - Chat: Reply and Mark as read, through the web's own chat routes.
 * - Calendar: Snooze (shown again here after [SNOOZE_MINUTES]); a task's reminder or card: Done
 *   (`POST /api/push/actions/task`).
 *
 * Requests carry the WebView's cookies, `X-Requested-With` (the server's CSRF check) and
 * `X-Active-Account`: the account whose push it is ([pickAccount]), as `GET /api/auth/accounts`
 * lists them for these cookies.
 */
object NotificationActions {
    const val SNOOZE_MINUTES = 10

    /** Longest reply sent (the server takes 10 000 characters for mail). */
    const val MAX_REPLY_CHARS = 10_000

    /** Mails kept per mail notification for its actions. */
    const val MAX_MAIL_REFS = 100

    /** A mail by folder and UID. */
    data class MailRef(val folder: String, val uid: Long)

    /**
     * The mails a mail notification stands for, kept in its extras as `uid TAB folder` lines.
     * [complete] is false when a push it adds up had none (an older server): then Mark as read
     * would leave some unread, so the notification offers no actions.
     */
    data class MailRefs(val refs: List<MailRef>, val complete: Boolean) {
        fun encode(): Array<String> = refs.map { "${it.uid}\t${it.folder}" }.toTypedArray()

        /** The single mail the notification is about, when it is about exactly one. */
        val single: MailRef? get() = refs.singleOrNull()?.takeIf { complete }

        val actionable: Boolean get() = complete && refs.isNotEmpty()

        /** The refs by folder, each folder's UIDs at most [MAX_MAIL_REFS]. */
        fun byFolder(): Map<String, List<Long>> = refs.groupBy({ it.folder }, { it.uid })

        companion object {
            val NONE = MailRefs(emptyList(), true)

            fun decode(lines: Array<String>?, complete: Boolean): MailRefs {
                val refs = lines.orEmpty().mapNotNull { line ->
                    val tab = line.indexOf('\t')
                    if (tab <= 0) return@mapNotNull null
                    val uid = line.substring(0, tab).toLongOrNull()?.takeIf { it in 1..0xFFFF_FFFFL } ?: return@mapNotNull null
                    MailRef(line.substring(tab + 1).ifEmpty { return@mapNotNull null }, uid)
                }
                return MailRefs(refs, complete)
            }

            /**
             * [previous] (null: nothing showing, start afresh) with a push's mails ([folder],
             * [uids]) added on top, at most [max]; a push without them makes the set incomplete.
             */
            fun add(previous: MailRefs?, folder: String?, uids: List<Long>?, max: Int = MAX_MAIL_REFS): MailRefs {
                val base = previous ?: NONE
                if (folder == null || uids.isNullOrEmpty()) return MailRefs(base.refs, false)
                val added = uids.map { MailRef(folder, it) }
                val all = (added + base.refs).distinct()
                return MailRefs(all.take(max), base.complete && all.size <= max)
            }
        }
    }

    /** The room id in a chat push's `#/chat/<room>` (percent-encoded), or null. */
    fun chatRoom(hash: String?): String? {
        if (hash == null || !hash.startsWith("#/chat/")) return null
        val room = Mailto.percentDecode(hash.removePrefix("#/chat/").substringBefore('/'))
        return room.takeIf { it.startsWith("!") && it.length <= 255 && it.none { c -> c.isWhitespace() || c.isISOControl() } }
    }

    /** The task id in `#/tasks/<list>/<task>`, or null (a board, a calendar). */
    fun task(hash: String?): String? {
        if (hash == null || !hash.startsWith("#/tasks/")) return null
        val parts = hash.removePrefix("#/tasks/").split('/')
        if (parts.size != 2 || parts[0].isEmpty() || parts[1].isEmpty()) return null
        val id = Mailto.percentDecode(parts[1])
        return id.takeIf { it.length <= 255 && it.none { c -> c.isWhitespace() || c.isISOControl() } }
    }

    /** Whether a reminder's or card's push is about one task: it gets Done. */
    fun isTask(p: PushPayload): Boolean = (p.kind == "reminder" || p.kind == "task") && task(p.hash) != null

    /** Whether a reminder push is an event's (not a task's, not "and N more"): it gets Snooze. */
    fun isSnoozable(p: PushPayload): Boolean = p.kind == "reminder" && p.start != null && task(p.hash) == null

    /** `encodeURIComponent`, for a room or task id in a path. */
    fun pathSegment(s: String): String {
        val out = StringBuilder()
        for (b in s.toByteArray(Charsets.UTF_8)) {
            val c = b.toInt() and 0xff
            if (c < 0x80 && (c.toChar().isLetterOrDigit() || "-_.!~*'()".indexOf(c.toChar()) >= 0)) {
                out.append(c.toChar())
            } else {
                out.append('%').append("0123456789ABCDEF"[c shr 4]).append("0123456789ABCDEF"[c and 15])
            }
        }
        return out.toString()
    }

    /** The server's short key for an account (`web_push::short_key` of the user hash, SHA-256 of the login). */
    fun accountKey(login: String): String = hex(sha256(hex(sha256(login)))).take(10)

    private fun sha256(s: String): ByteArray = MessageDigest.getInstance("SHA-256").digest(s.toByteArray(Charsets.UTF_8))

    private fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it) }

    /**
     * The account id to act as, from `GET /api/auth/accounts`: the signed-in account the push is
     * for ([key]); without a key (an older server) the only one signed in. Null: not signed in
     * (or not as that account), so the app has to be opened.
     */
    fun pickAccount(accountsJson: String?, key: String?): String? {
        val list = try {
            JSONObject(accountsJson ?: return null).optJSONArray("accounts") ?: return null
        } catch (_: JSONException) {
            return null
        }
        val accounts = (0 until list.length()).mapNotNull { i ->
            val a = list.optJSONObject(i) ?: return@mapNotNull null
            if (a.optBoolean("external", false)) return@mapNotNull null
            val id = a.optString("id", "").takeIf { it.isNotEmpty() } ?: return@mapNotNull null
            id to a.optString("email", "")
        }
        if (key == null) return accounts.singleOrNull()?.first
        return accounts.firstOrNull { (_, email) -> email.isNotEmpty() && accountKey(email) == key }?.first
    }

    enum class Outcome { DONE, SIGNED_OUT, FAILED }

    /** What an answer means: 2xx done; 401 (or 403 for a password to change) signed out; else failed. */
    fun outcome(status: Int, body: String?): Outcome = when {
        status in 200..299 -> Outcome.DONE
        status == 401 -> Outcome.SIGNED_OUT
        status == 403 && body?.contains("PASSWORD_CHANGE_REQUIRED") == true -> Outcome.SIGNED_OUT
        else -> Outcome.FAILED
    }

    enum class MailAction(val wire: String) { READ("read"), ARCHIVE("archive"), TRASH("trash") }

    /** A mail notification's button, by its name in the push's `mail_actions`. */
    enum class MailButton(val wire: String) { REPLY("reply"), READ("read"), ARCHIVE("archive"), DELETE("delete") }

    /** Most buttons Android shows on a notification. */
    const val MAX_MAIL_BUTTONS = 3

    /**
     * A mail notification's buttons, in order (#170). [chosen] is the push's `mail_actions`, the
     * user's choice in Settings → Mobile: the known ones, each once, at most [MAX_MAIL_BUTTONS].
     * Without it (an older server) the app's own: Reply, Mark as read, Archive and Delete (phones
     * show the first three, watches all). Reply, Archive and Delete only when it is about one mail
     * ([single]); about several only Mark as read, if chosen.
     */
    fun mailButtons(chosen: List<String>?, single: Boolean): List<MailButton> {
        val buttons = if (chosen == null) {
            MailButton.entries.toList()
        } else {
            chosen.mapNotNull { name -> MailButton.entries.firstOrNull { it.wire == name } }.distinct().take(MAX_MAIL_BUTTONS)
        }
        return if (single) buttons else buttons.filter { it == MailButton.READ }
    }

    /** One request: method, path on the server, JSON body. */
    data class Request(val method: String, val path: String, val body: String)

    fun mailAction(action: MailAction, folder: String, uids: List<Long>): Request =
        Request("POST", "/api/push/actions/mail", JSONObject().put("action", action.wire).put("folder", folder).put("uids", JSONArray(uids)).toString())

    fun mailReply(ref: MailRef, text: String): Request =
        Request("POST", "/api/push/actions/reply", JSONObject().put("folder", ref.folder).put("uid", ref.uid).put("text", text).toString())

    /** A chat reply as typed (no Markdown), as the web's composer sends plain text. */
    fun chatReply(room: String, text: String): Request =
        Request("POST", "/api/chat/rooms/${pathSegment(room)}/messages", JSONObject().put("body", text).put("plain", true).toString())

    fun chatRead(room: String, event: String): Request =
        Request("POST", "/api/chat/rooms/${pathSegment(room)}/read", JSONObject().put("event_id", event).toString())

    /** `POST`, not the web's `PATCH /api/tasks/{id}`: HttpURLConnection has no PATCH. */
    fun taskDone(task: String): Request =
        Request("POST", "/api/push/actions/task", JSONObject().put("id", task).toString())

    /** A typed reply as sent: trimmed, at most [MAX_REPLY_CHARS]; null when empty. */
    fun replyText(typed: CharSequence?): String? =
        typed?.toString()?.trim()?.takeIf { it.isNotEmpty() }?.take(MAX_REPLY_CHARS)
}
