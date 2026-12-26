package se.sensnology.rave

import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import se.sensnology.rave.core.ScanPresets
import se.sensnology.rave.push.ConversationShortcuts

/**
 * The scan folders as launcher shortcuts ("Scan to Private"), next to the static *Scan* and
 * *Change server* (res/xml/shortcuts.xml). Dynamic shortcuts: as many as the launcher takes, in
 * the user's order, before the chats' conversation shortcuts ([ConversationShortcuts]), which
 * make room for them; each can be pinned to the home screen like any other. A preset the user
 * removes has its pinned copy turned off; signing out and *Change server* remove them all.
 */
object ScanShortcuts {
    private const val TAG = "Rave"

    /** The page's list: kept, and the shortcuts made to match (only when it changed). */
    fun publish(context: Context, prefs: Prefs, presets: List<ScanPresets.Preset>) {
        val before = ScanPresets.decode(prefs.scanPresets)
        if (before == presets && prefs.scanPresets != null) return
        try {
            val gone = ScanPresets.gone(before, presets)
            if (gone.isNotEmpty()) ShortcutManagerCompat.disableShortcuts(context, gone, context.getString(R.string.scan_preset_shortcut_gone))
            val all = presets.mapIndexed { i, p -> info(context, p, i) }
            // A preset back after it was removed (or after signing out): its pinned copy works again.
            if (all.isNotEmpty()) ShortcutManagerCompat.enableShortcuts(context, all)
            val max = ShortcutManagerCompat.getMaxShortcutCountPerActivity(context)
            val shown = ScanPresets.forLauncher(presets, max).map { p -> all.first { it.id == ScanPresets.shortcutId(p) } }
            // Not setDynamicShortcuts: that would drop the chats' conversation shortcuts too. The
            // scan folders no longer shown go, and conversations make room (least recent first).
            val stale = ShortcutManagerCompat.getDynamicShortcuts(context)
                .map { it.id }
                .filter { id -> id.startsWith(ScanPresets.SHORTCUT_PREFIX) && shown.none { it.id == id } }
            val crowded = ConversationShortcuts.overflow(context, max - ScanPresets.STATIC_SHORTCUTS - shown.size)
            if (stale.isNotEmpty() || crowded.isNotEmpty()) ShortcutManagerCompat.removeDynamicShortcuts(context, stale + crowded)
            if (shown.isNotEmpty()) ShortcutManagerCompat.addDynamicShortcuts(context, shown)
            // Pinned copies of those past the limit get the new name too.
            val rest = all.filter { a -> shown.none { it.id == a.id } }
            if (rest.isNotEmpty()) ShortcutManagerCompat.updateShortcuts(context, rest)
            prefs.scanPresets = ScanPresets.encode(presets)
        } catch (e: Exception) {
            // Rate limited or refused by the launcher: tried again with the next list.
            Log.w(TAG, "Scan shortcuts not updated: ${e.javaClass.simpleName}")
        }
    }

    /** A scan folder's shortcut was used: the launcher may rank it higher. */
    fun reportUsed(context: Context, presetId: String) {
        try {
            ShortcutManagerCompat.reportShortcutUsed(context, ScanPresets.SHORTCUT_PREFIX + presetId)
        } catch (e: Exception) {
            Log.w(TAG, "Shortcut use not reported: ${e.javaClass.simpleName}")
        }
    }

    /** Signed out, or another server: no scan folder shortcut is left working. */
    fun clear(context: Context, prefs: Prefs) {
        val before = ScanPresets.decode(prefs.scanPresets)
        prefs.scanPresets = null
        try {
            ShortcutManagerCompat.removeAllDynamicShortcuts(context)
            if (before.isNotEmpty()) {
                ShortcutManagerCompat.disableShortcuts(context, before.map { ScanPresets.shortcutId(it) }, context.getString(R.string.scan_preset_shortcut_signed_out))
            }
        } catch (e: Exception) {
            Log.w(TAG, "Scan shortcuts not cleared: ${e.javaClass.simpleName}")
        }
    }

    private fun info(context: Context, preset: ScanPresets.Preset, rank: Int): ShortcutInfoCompat {
        val intent = Intent(context, MainActivity::class.java)
            .setAction(MainActivity.ACTION_SCAN)
            .putExtra(MainActivity.EXTRA_SCAN_PRESET, preset.id)
        return ShortcutInfoCompat.Builder(context, ScanPresets.shortcutId(preset))
            .setShortLabel(preset.name)
            .setLongLabel(context.getString(R.string.scan_preset_shortcut_long, preset.name))
            .setIcon(IconCompat.createWithResource(context, R.drawable.ic_shortcut_scan))
            .setIntent(intent)
            .setRank(rank)
            .build()
    }
}
