package se.sensnology.rave.push

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.webkit.CookieManager
import android.webkit.WebSettings
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import se.sensnology.rave.BuildConfig
import se.sensnology.rave.Prefs
import se.sensnology.rave.R
import se.sensnology.rave.core.NotificationActions
import se.sensnology.rave.core.NotificationActions.MailAction
import se.sensnology.rave.core.NotificationActions.MailButton
import se.sensnology.rave.core.NotificationActions.MailRefs
import se.sensnology.rave.core.NotificationActions.Outcome
import se.sensnology.rave.core.Origin
import se.sensnology.rave.core.PushPayload
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.Executors

/**
 * The buttons on the app's notifications (#170), and what pressing one does
 * ([NotificationActionReceiver]); see [NotificationActions] for what each acts on. Nothing opens
 * the app: the request goes from here with the WebView's cookies, then the notification goes (or,
 * for a chat reply, shows it). Signed out: a notification that opens the app at the message. Any
 * other failure: a toast, and the notification stays.
 */
object NotificationAction {
    private const val PREFIX = "se.sensnology.rave.action."
    const val MAIL_READ = PREFIX + "MAIL_READ"
    const val MAIL_ARCHIVE = PREFIX + "MAIL_ARCHIVE"
    const val MAIL_DELETE = PREFIX + "MAIL_DELETE"
    const val MAIL_REPLY = PREFIX + "MAIL_REPLY"
    const val CHAT_READ = PREFIX + "CHAT_READ"
    const val CHAT_REPLY = PREFIX + "CHAT_REPLY"
    const val SNOOZE = PREFIX + "SNOOZE"
    const val TASK_DONE = PREFIX + "TASK_DONE"

    /** A snoozed reminder's time is up: show it again. */
    const val SHOW_AGAIN = PREFIX + "SHOW_AGAIN"

    /** The RemoteInput's key: the typed reply. */
    const val REPLY_KEY = "se.sensnology.rave.REPLY"

    const val EXTRA_TAG = "se.sensnology.rave.TAG"
    const val EXTRA_HASH = "se.sensnology.rave.HASH"
    const val EXTRA_ACCOUNT = "se.sensnology.rave.ACCOUNT"
    const val EXTRA_REFS = "se.sensnology.rave.REFS"
    const val EXTRA_ROOM = "se.sensnology.rave.ROOM"
    const val EXTRA_EVENT = "se.sensnology.rave.EVENT"
    const val EXTRA_TASK = "se.sensnology.rave.TASK"
    const val EXTRA_PAYLOAD = "se.sensnology.rave.PAYLOAD"

    /** Tag of the "sign in again" notification. */
    private const val SIGNED_OUT_TAG = "rave-signed-out"

    /**
     * The mail notification's buttons, as the user chose them in Settings → Mobile (the push's
     * `mail_actions`, see [NotificationActions.mailButtons]): Mark as read on all it lists; with
     * exactly one mail also Reply, Archive and Delete. From an older server: Reply, Mark as read,
     * Archive and Delete, of which phones show the first three.
     */
    fun addMail(context: Context, b: NotificationCompat.Builder, tag: String, p: PushPayload, refs: MailRefs) {
        if (!refs.actionable) return
        val base = extras(tag, p).apply { putStringArray(EXTRA_REFS, refs.encode()) }
        for (button in NotificationActions.mailButtons(p.mailActions, refs.single != null)) {
            b.addAction(
                when (button) {
                    MailButton.REPLY -> replyAction(context, MAIL_REPLY, tag, base)
                    MailButton.READ -> mailAction(context, R.string.action_mark_read, MAIL_READ, NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ, tag, base)
                    MailButton.ARCHIVE -> mailAction(context, R.string.action_archive, MAIL_ARCHIVE, NotificationCompat.Action.SEMANTIC_ACTION_ARCHIVE, tag, base)
                    MailButton.DELETE -> mailAction(context, R.string.action_delete, MAIL_DELETE, NotificationCompat.Action.SEMANTIC_ACTION_DELETE, tag, base)
                },
            )
        }
    }

    private fun mailAction(context: Context, label: Int, action: String, semantic: Int, tag: String, extras: Bundle): NotificationCompat.Action =
        NotificationCompat.Action.Builder(R.drawable.ic_stat_mail, context.getString(label), broadcast(context, action, tag, extras))
            .setSemanticAction(semantic)
            .setShowsUserInterface(false)
            .build()

    /** A chat conversation's buttons: Reply and Mark as read. */
    fun addChat(context: Context, b: NotificationCompat.Builder, tag: String, p: PushPayload) {
        val room = NotificationActions.chatRoom(p.hash) ?: return
        val base = extras(tag, p).apply {
            putString(EXTRA_ROOM, room)
            p.event?.let { putString(EXTRA_EVENT, it) }
        }
        b.addAction(replyAction(context, CHAT_REPLY, tag, base))
        if (p.event != null) {
            b.addAction(
                NotificationCompat.Action.Builder(R.drawable.ic_stat_mail, context.getString(R.string.action_mark_read), broadcast(context, CHAT_READ, tag, base))
                    .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ)
                    .setShowsUserInterface(false)
                    .build(),
            )
        }
    }

    /** A reminder's Snooze, a task's Done. */
    fun addOther(context: Context, b: NotificationCompat.Builder, tag: String, p: PushPayload) {
        if (NotificationActions.isSnoozable(p)) {
            val base = extras(tag, p).apply { putString(EXTRA_PAYLOAD, p.toJson()) }
            val label = context.getString(R.string.action_snooze, NotificationActions.SNOOZE_MINUTES)
            b.addAction(
                NotificationCompat.Action.Builder(R.drawable.ic_stat_calendar, label, broadcast(context, SNOOZE, tag, base))
                    .setShowsUserInterface(false)
                    .build(),
            )
        }
        val task = NotificationActions.task(p.hash)
        if (NotificationActions.isTask(p) && task != null) {
            val base = extras(tag, p).apply { putString(EXTRA_TASK, task) }
            b.addAction(
                NotificationCompat.Action.Builder(R.drawable.ic_stat_mail, context.getString(R.string.action_done), broadcast(context, TASK_DONE, tag, base))
                    .setShowsUserInterface(false)
                    .build(),
            )
        }
    }

    private fun extras(tag: String, p: PushPayload) = Bundle().apply {
        putString(EXTRA_TAG, tag)
        putString(EXTRA_HASH, p.hash)
        p.account?.let { putString(EXTRA_ACCOUNT, it) }
    }

    private fun replyAction(context: Context, action: String, tag: String, extras: Bundle): NotificationCompat.Action {
        val input = RemoteInput.Builder(REPLY_KEY).setLabel(context.getString(R.string.action_reply_hint)).build()
        // Mutable: the system adds the typed text to it.
        val intent = PendingIntent.getBroadcast(
            context,
            (tag + action).hashCode(),
            Intent(context, NotificationActionReceiver::class.java).setAction(action).putExtras(extras),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        return NotificationCompat.Action.Builder(R.drawable.ic_stat_mail, context.getString(R.string.action_reply), intent)
            .addRemoteInput(input)
            .setAllowGeneratedReplies(false)
            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
            .setShowsUserInterface(false)
            .build()
    }

    private fun broadcast(context: Context, action: String, tag: String, extras: Bundle): PendingIntent = PendingIntent.getBroadcast(
        context,
        (tag + action).hashCode(),
        Intent(context, NotificationActionReceiver::class.java).setAction(action).putExtras(extras),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    /** Runs a pressed button; on a background thread. */
    fun run(context: Context, intent: Intent) {
        val tag = intent.getStringExtra(EXTRA_TAG) ?: return
        val hash = intent.getStringExtra(EXTRA_HASH) ?: ""
        when (intent.action) {
            SNOOZE -> snooze(context, tag, intent.getStringExtra(EXTRA_PAYLOAD))
            SHOW_AGAIN -> intent.getStringExtra(EXTRA_PAYLOAD)?.let { PushPayload.parse(it) }?.let { Notifier.show(context, it) }
            else -> act(context, intent, tag, hash)
        }
    }

    private fun act(context: Context, intent: Intent, tag: String, hash: String) {
        val action = intent.action ?: return
        val reply = NotificationActions.replyText(RemoteInput.getResultsFromIntent(intent)?.getCharSequence(REPLY_KEY))
        if ((action == MAIL_REPLY || action == CHAT_REPLY) && reply == null) {
            // Sent empty: nothing to do, but the reply field must close.
            Notifier.repost(context, tag)
            return
        }
        val refs = MailRefs.decode(intent.getStringArrayExtra(EXTRA_REFS), true)
        val room = intent.getStringExtra(EXTRA_ROOM)
        val requests = when (action) {
            MAIL_READ -> refs.byFolder().map { (folder, uids) -> NotificationActions.mailAction(MailAction.READ, folder, uids) }
            MAIL_ARCHIVE -> listOfNotNull(refs.single?.let { NotificationActions.mailAction(MailAction.ARCHIVE, it.folder, listOf(it.uid)) })
            MAIL_DELETE -> listOfNotNull(refs.single?.let { NotificationActions.mailAction(MailAction.TRASH, it.folder, listOf(it.uid)) })
            // Answered: read too.
            MAIL_REPLY -> refs.single?.let { listOf(NotificationActions.mailReply(it, reply!!), NotificationActions.mailAction(MailAction.READ, it.folder, listOf(it.uid))) }.orEmpty()
            CHAT_READ -> listOfNotNull(room?.let { r -> intent.getStringExtra(EXTRA_EVENT)?.let { NotificationActions.chatRead(r, it) } })
            CHAT_REPLY -> listOfNotNull(room?.let { NotificationActions.chatReply(it, reply!!) })
            TASK_DONE -> listOfNotNull(intent.getStringExtra(EXTRA_TASK)?.let { NotificationActions.taskDone(it) })
            else -> emptyList()
        }
        if (requests.isEmpty()) {
            if (reply != null) Notifier.repost(context, tag)
            return
        }
        val outcome = perform(context, intent.getStringExtra(EXTRA_ACCOUNT), requests)
        when (outcome) {
            Outcome.DONE -> when (action) {
                CHAT_REPLY -> Notifier.chatReplied(context, tag, reply!!)
                else -> {
                    Notifier.cancel(context, tag)
                    if (action == MAIL_REPLY) toast(context, R.string.action_reply_sent)
                }
            }
            Outcome.SIGNED_OUT -> {
                // A reply's field shows "sending" until the notification is posted again.
                if (reply != null) Notifier.repost(context, tag)
                signedOut(context, hash)
            }
            Outcome.FAILED -> {
                if (reply != null) Notifier.repost(context, tag)
                toast(context, R.string.action_failed)
            }
        }
    }

    /** The requests in order as the push's account; the first that does not go stops the rest. */
    private fun perform(context: Context, accountKey: String?, requests: List<NotificationActions.Request>): Outcome {
        val origin = Prefs(context).origin ?: return Outcome.SIGNED_OUT
        val client = Client(context, origin)
        val accounts = client.call("GET", "/api/auth/accounts", null, null)
        if (accounts.status !in 200..299) return NotificationActions.outcome(accounts.status, accounts.body)
        val account = NotificationActions.pickAccount(accounts.body, accountKey) ?: return Outcome.SIGNED_OUT
        for (r in requests) {
            val answer = client.call(r.method, r.path, r.body, account)
            val outcome = NotificationActions.outcome(answer.status, answer.body)
            if (outcome != Outcome.DONE) {
                Log.w(TAG, "Notification action: ${r.path} answered ${answer.status}")
                return outcome
            }
        }
        return Outcome.DONE
    }

    /** Gone for now, shown again (and alerting) in [NotificationActions.SNOOZE_MINUTES]. */
    private fun snooze(context: Context, tag: String, payload: String?) {
        if (payload == null) return
        val alarms = context.getSystemService(AlarmManager::class.java) ?: return
        val again = PendingIntent.getBroadcast(
            context,
            (tag + SHOW_AGAIN).hashCode(),
            Intent(context, NotificationActionReceiver::class.java).setAction(SHOW_AGAIN).putExtra(EXTRA_TAG, tag).putExtra(EXTRA_PAYLOAD, payload),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        // Inexact: no exact-alarm permission; Doze may hold it back a few minutes.
        alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + NotificationActions.SNOOZE_MINUTES * 60_000L, again)
        Notifier.cancel(context, tag)
    }

    /** The session is gone: a notification that opens the app at the message, to sign in again. */
    private fun signedOut(context: Context, hash: String) {
        val b = NotificationCompat.Builder(context, Notifier.CHANNEL_MAIL)
            .setSmallIcon(R.drawable.ic_stat_mail)
            .setContentTitle(context.getString(R.string.action_signed_out_title))
            .setContentText(context.getString(R.string.action_signed_out_text))
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setContentIntent(Notifier.openIntent(context, hash, SIGNED_OUT_TAG.hashCode()))
        Notifier.notify(context, SIGNED_OUT_TAG, b)
    }

    private fun toast(context: Context, text: Int) {
        Handler(Looper.getMainLooper()).post { Toast.makeText(context, text, Toast.LENGTH_SHORT).show() }
    }

    private const val TAG = "RavePush"

    /** An answer: the status (-1: no answer) and the body, if read. */
    class Answer(val status: Int, val body: String?)

    /** HTTPS to the user's Rave server with the WebView's cookies for it (as [se.sensnology.rave.Downloads]). */
    private class Client(private val context: Context, private val origin: Origin) {
        private val userAgent: String? = try {
            "${WebSettings.getDefaultUserAgent(context)} RaveMail/${BuildConfig.VERSION_NAME}"
        } catch (_: RuntimeException) {
            null
        }

        fun call(method: String, path: String, body: String?, account: String?): Answer {
            val url = origin.url(path)
            var conn: HttpURLConnection? = null
            return try {
                val c = URL(url).openConnection() as HttpURLConnection
                conn = c
                c.requestMethod = method
                // A receiver has about ten seconds: short, so a dead network fails in time.
                c.connectTimeout = 8_000
                c.readTimeout = 10_000
                c.instanceFollowRedirects = false
                c.useCaches = false
                CookieManager.getInstance().getCookie(url)?.let { c.setRequestProperty("Cookie", it) }
                userAgent?.let { c.setRequestProperty("User-Agent", it) }
                c.setRequestProperty("Accept", "application/json")
                // The server's CSRF check for state-changing requests.
                c.setRequestProperty("X-Requested-With", "XMLHttpRequest")
                account?.let { c.setRequestProperty("X-Active-Account", it) }
                if (body != null) {
                    c.doOutput = true
                    c.setRequestProperty("Content-Type", "application/json")
                    c.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
                }
                val status = c.responseCode
                val stream = if (status in 200..299) c.inputStream else c.errorStream
                val text = stream?.use { s -> readAtMost(s, MAX_ANSWER) }
                Answer(status, text)
            } catch (e: Exception) {
                Log.w(TAG, "Notification action request failed: ${e.javaClass.simpleName}")
                Answer(-1, null)
            } finally {
                conn?.disconnect()
            }
        }

        private fun readAtMost(s: java.io.InputStream, max: Int): String {
            val out = java.io.ByteArrayOutputStream()
            val buf = ByteArray(8192)
            while (out.size() < max) {
                val n = s.read(buf, 0, minOf(buf.size, max - out.size()))
                if (n < 0) break
                out.write(buf, 0, n)
            }
            return out.toString("UTF-8")
        }

        companion object {
            private const val MAX_ANSWER = 256 * 1024
        }
    }
}

/** A notification's button was pressed (or a snoozed reminder is due): done off the main thread. */
class NotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        val app = context.applicationContext
        worker.execute {
            try {
                NotificationAction.run(app, intent)
            } catch (e: RuntimeException) {
                Log.w("RavePush", "Notification action failed: ${e.javaClass.simpleName}")
            } finally {
                pending.finish()
            }
        }
    }

    companion object {
        /** One at a time: two presses on the same notification go in order. */
        private val worker = Executors.newSingleThreadExecutor()
    }
}
