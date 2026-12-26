package se.sensnology.rave.core

import java.security.MessageDigest

/**
 * Notifications as Android *conversations* (Android 11+): the person's picture on the left with
 * the app's badge in its corner, in the conversation section of the shade. Android shows a
 * `MessagingStyle` notification that way only when it names a long-lived dynamic shortcut for the
 * conversation, so each chat room, and each contact with a photo whose mail is shown as one, gets
 * a shortcut (`ConversationShortcuts`). Pure, so it can be tested without Android.
 *
 * - Ids: [CHAT_PREFIX] + the room's key, [MAIL_PREFIX] + the key of the sender's address (the
 *   server's short keys, 10 hex characters of SHA-256: [shortKey]), never a name or an address.
 * - The launcher counts dynamic shortcuts against one limit with the static ones and the scan
 *   folders', so conversations keep to [budget] and the least recently changed go first
 *   ([toRemove], [overflow]).
 */
object Conversations {
    const val CHAT_PREFIX = "chat-"
    const val MAIL_PREFIX = "mail-"

    /** Most conversation shortcuts kept, whatever room the launcher leaves. */
    const val MAX = 8

    /** Their rank: after the scan folders' (0, 1, …) in the launcher's menu. */
    const val RANK = 100

    private val KEY = Regex("^[0-9a-f]{6,32}$")

    fun chatId(roomKey: String?): String? = roomKey?.takeIf { KEY.matches(it) }?.let { CHAT_PREFIX + it }

    fun mailId(senderKey: String?): String? = senderKey?.takeIf { KEY.matches(it) }?.let { MAIL_PREFIX + it }

    /** One of ours (not a scan folder's or another kind). */
    fun isConversation(id: String?): Boolean {
        if (id == null) return false
        val key = when {
            id.startsWith(CHAT_PREFIX) -> id.removePrefix(CHAT_PREFIX)
            id.startsWith(MAIL_PREFIX) -> id.removePrefix(MAIL_PREFIX)
            else -> return false
        }
        return KEY.matches(key)
    }

    /** The server's short key of a room or address (`web_push::short_key`): 10 hex characters of SHA-256. */
    fun shortKey(id: String): String =
        MessageDigest.getInstance("SHA-256").digest(id.toByteArray(Charsets.UTF_8)).take(5).joinToString("") { "%02x".format(it) }

    /** The room a hash shows (`#/chat/<room id, percent-encoded>`, maybe more after it), else null. */
    fun roomOf(hash: String?): String? {
        val rest = hash?.removePrefix("#")?.takeIf { it.startsWith("/chat/") }?.removePrefix("/chat/") ?: return null
        val part = rest.substringBefore('/').substringBefore('?')
        if (part.isEmpty()) return null
        val room = Mailto.percentDecode(part)
        return room.takeIf { it.startsWith("!") && it.length <= 255 && it.none { c -> c.isWhitespace() || c.isISOControl() } }
    }

    /** The shortcut of the room a hash shows (the page or a notification opened it). */
    fun chatIdOfHash(hash: String?): String? = roomOf(hash)?.let { CHAT_PREFIX + shortKey(it) }

    /**
     * How many conversation shortcuts fit beside [others] dynamic ones (the scan folders') and
     * the static ones under the launcher's [maxPerActivity]: at least one, at most [MAX].
     */
    fun budget(maxPerActivity: Int, others: Int): Int =
        (maxPerActivity - ScanPresets.STATIC_SHORTCUTS - others).coerceIn(1, MAX)

    /** Of [existing] (id → last changed), those past the [keep] most recent: the ones to remove. */
    fun overflow(existing: Map<String, Long>, keep: Int): List<String> =
        existing.entries.sortedWith(compareByDescending<Map.Entry<String, Long>> { it.value }.thenBy { it.key })
            .drop(keep.coerceAtLeast(0))
            .map { it.key }

    /** What to remove so [adding] (new or again) fits among [existing] within [budget]. */
    fun toRemove(existing: Map<String, Long>, adding: String, budget: Int): List<String> =
        overflow(existing - adding, budget.coerceAtLeast(1) - 1)

    /**
     * A mail push shown as a conversation with its sender: the server says so (a contact with a
     * photo, and the user's setting), the photo came, and it is about one mail (not the stacked
     * list of several).
     */
    fun mailAsConversation(p: PushPayload, stacked: Boolean, hasPicture: Boolean): Boolean =
        p.conversation && !stacked && hasPicture && !p.sender.isNullOrBlank() && mailId(p.senderKey) != null

    /** The subject of a mail push's "Sender – Subject" title (the whole title when it is not that). */
    fun mailSubject(title: String, sender: String?): String {
        val prefix = sender?.let { "$it – " } ?: return title
        return if (title.startsWith(prefix) && title.length > prefix.length) title.removePrefix(prefix) else title
    }

    /** The letter of a picture drawn for one without a photo: as the web app's (`lib/avatar.ts`). */
    fun initial(name: String?, seed: String): String {
        for (source in listOfNotNull(name, seed)) {
            var i = 0
            while (i < source.length) {
                val cp = source.codePointAt(i)
                if (Character.isLetterOrDigit(cp)) return String(Character.toChars(cp)).uppercase()
                i += Character.charCount(cp)
            }
        }
        return "?"
    }

    private val HUES = intArrayOf(4, 24, 42, 90, 145, 174, 199, 222, 258, 285, 316, 340)

    /** The colour (opaque ARGB) the web app gives [seed]: `hsl(hue 45% 42%)` (`lib/avatar.ts`). */
    fun color(seed: String): Int {
        var h = 0L
        seed.lowercase().codePoints().forEach { h = (h * 31 + it) and 0xFFFF_FFFFL }
        return hsl(HUES[(h % HUES.size).toInt()].toDouble(), 0.45, 0.42)
    }

    private fun hsl(h: Double, s: Double, l: Double): Int {
        val a = s * minOf(l, 1 - l)
        fun f(n: Int): Int {
            val k = (n + h / 30) % 12
            val v = l - a * maxOf(-1.0, minOf(k - 3, 9 - k, 1.0))
            return Math.round(v * 255).toInt().coerceIn(0, 255)
        }
        return (0xFF shl 24) or (f(0) shl 16) or (f(8) shl 8) or f(4)
    }
}
