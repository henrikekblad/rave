package se.sensnology.rave.push

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Typeface
import android.util.Log
import androidx.core.app.Person
import androidx.core.content.LocusIdCompat
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import se.sensnology.rave.MainActivity
import se.sensnology.rave.core.Conversations
import se.sensnology.rave.core.PushPayload

/**
 * The long-lived shortcuts that make chat rooms (and mail from contacts with a photo) Android
 * conversations: the person's (or room's) picture with the app's badge in its corner. See
 * [Conversations] for the ids and the limit. Pushed with each notification
 * (`pushDynamicShortcut`, not rate limited), the least recently changed removed first; tapping
 * one opens what the notification opens. Signing out and *Change server* remove them all.
 */
object ConversationShortcuts {
    private const val TAG = "RavePush"

    /** The system's long-lived shortcuts of conversations (`ShortcutInfo.SHORTCUT_CATEGORY_CONVERSATION`). */
    private const val CATEGORY_CONVERSATION = "android.shortcut.conversation"

    /** Side of drawn and padded icons, pixels (an adaptive icon's 108 dp at 2x). */
    private const val ICON_PX = 216

    /**
     * A chat room's shortcut: the person's photo in a one-to-one chat, else a letter on the
     * room's colour (as the web app draws rooms without a picture). Returns its id, or null when
     * it could not be made (then the notification shows as before).
     */
    fun forChat(context: Context, p: PushPayload, sender: Person, photo: Bitmap?): String? {
        val id = Conversations.chatId(p.roomKey) ?: return null
        val name = (if (p.group) p.room else p.room ?: p.sender) ?: p.title
        val seed = Conversations.roomOf(p.hash) ?: p.roomKey ?: name
        val icon = if (!p.group && photo != null) adaptive(photo) else drawn(name, seed)
        // A group's shortcut names the one who wrote last: Android needs a person, not all members.
        return publish(context, id, name, arrayOf(sender), icon, p.hash)
    }

    /** A contact's shortcut, for their mail shown as a conversation: their photo. */
    fun forMail(context: Context, p: PushPayload, sender: Person, photo: Bitmap): String? {
        val id = Conversations.mailId(p.senderKey) ?: return null
        return publish(context, id, p.sender ?: p.title, arrayOf(sender), adaptive(photo), p.hash)
    }

    private fun publish(context: Context, id: String, name: String, persons: Array<Person>, icon: IconCompat, hash: String): String? {
        val label = name.ifBlank { "?" }.take(MAX_LABEL)
        val intent = Intent(context, MainActivity::class.java)
            .setAction(MainActivity.ACTION_OPEN)
            .putExtra(MainActivity.EXTRA_HASH, hash)
            .putExtra(MainActivity.EXTRA_CONVERSATION, id)
        val info = ShortcutInfoCompat.Builder(context, id)
            .setShortLabel(label)
            .setLongLabel(label)
            .setIcon(icon)
            .setIntent(intent)
            .setLongLived(true)
            .setPersons(persons)
            .setLocusId(LocusIdCompat(id))
            .setCategories(setOf(CATEGORY_CONVERSATION))
            .setRank(Conversations.RANK)
            .build()
        return try {
            val max = ShortcutManagerCompat.getMaxShortcutCountPerActivity(context)
            val dynamic = ShortcutManagerCompat.getDynamicShortcuts(context)
            val others = dynamic.count { !Conversations.isConversation(it.id) }
            val existing = dynamic.filter { Conversations.isConversation(it.id) }.associate { it.id to it.lastChangedTimestamp }
            val gone = Conversations.toRemove(existing, id, Conversations.budget(max, others))
            if (gone.isNotEmpty()) ShortcutManagerCompat.removeDynamicShortcuts(context, gone)
            ShortcutManagerCompat.pushDynamicShortcut(context, info)
            id
        } catch (e: Exception) {
            Log.w(TAG, "Conversation shortcut not published: ${e.javaClass.simpleName}")
            null
        }
    }

    /**
     * Conversation shortcuts past [keep] (the least recently changed), for the scan folders
     * taking the launcher's room ([se.sensnology.rave.ScanShortcuts]).
     */
    fun overflow(context: Context, keep: Int): List<String> = try {
        val existing = ShortcutManagerCompat.getDynamicShortcuts(context)
            .filter { Conversations.isConversation(it.id) }
            .associate { it.id to it.lastChangedTimestamp }
        Conversations.overflow(existing, keep)
    } catch (e: Exception) {
        Log.w(TAG, "Conversation shortcuts not read: ${e.javaClass.simpleName}")
        emptyList()
    }

    /** The user opened a conversation (from its notification, its shortcut or in the app). */
    fun reportUsed(context: Context, id: String?) {
        if (!Conversations.isConversation(id)) return
        try {
            ShortcutManagerCompat.reportShortcutUsed(context, id!!)
        } catch (e: Exception) {
            Log.w(TAG, "Conversation use not reported: ${e.javaClass.simpleName}")
        }
    }

    /** Signed out, or another server: no conversation is left, cached by the system or not. */
    fun clear(context: Context) {
        try {
            val ids = ShortcutManagerCompat.getShortcuts(
                context,
                ShortcutManagerCompat.FLAG_MATCH_DYNAMIC or ShortcutManagerCompat.FLAG_MATCH_CACHED,
            ).map { it.id }.filter { Conversations.isConversation(it) }
            if (ids.isNotEmpty()) ShortcutManagerCompat.removeLongLivedShortcuts(context, ids)
        } catch (e: Exception) {
            Log.w(TAG, "Conversation shortcuts not cleared: ${e.javaClass.simpleName}")
        }
    }

    /**
     * [photo] as an adaptive icon: the system masks (rounds) the middle two thirds of it, so the
     * photo goes there whole, over a stretched copy for the edges launchers show while animating.
     */
    private fun adaptive(photo: Bitmap): IconCompat {
        val out = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888)
        val c = Canvas(out)
        val paint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
        val src = Rect(0, 0, photo.width, photo.height)
        c.drawBitmap(photo, src, RectF(0f, 0f, ICON_PX.toFloat(), ICON_PX.toFloat()), paint)
        val inset = ICON_PX / 6f
        c.drawBitmap(photo, src, RectF(inset, inset, ICON_PX - inset, ICON_PX - inset), paint)
        return IconCompat.createWithAdaptiveBitmap(out)
    }

    /** A letter on a colour, as the web app draws a picture for one without a photo. */
    private fun drawn(name: String, seed: String): IconCompat {
        val out = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888)
        val c = Canvas(out)
        c.drawColor(Conversations.color(seed))
        val text = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFFFFFFF.toInt()
            textAlign = Paint.Align.CENTER
            textSize = ICON_PX * 0.3f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
        }
        val y = ICON_PX / 2f - (text.descent() + text.ascent()) / 2
        c.drawText(Conversations.initial(name, seed), ICON_PX / 2f, y, text)
        return IconCompat.createWithAdaptiveBitmap(out)
    }

    private const val MAX_LABEL = 60
}
