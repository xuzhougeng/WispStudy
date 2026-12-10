package com.wisp.study.android

import android.content.Context
import android.content.Intent
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import androidx.core.net.toUri
import com.wisp.study.remote.OpenLink
import com.wisp.study.remote.at
import com.wisp.study.remote.text
import kotlinx.serialization.json.JsonElement

/**
 * The papers opened lately, as the launcher's shortcuts: the nearest Android has to the iPhone's Spotlight. Android
 * gives an app no index of its own content in the system's search; a launcher shows an app's shortcuts when its icon
 * is held, and some (Pixel's) find them by their words in its search. The system keeps at most a few (about 15), so
 * the newest paper opened takes the place of the oldest. Taken only while paired, never in the demo; 取消配对 on either
 * side takes them out, and one pinned to the home screen is disabled. A shortcut opens the paper through its
 * `wisp-study://open` link. docs/dev/mobile.md, "The Android app".
 */
class PaperShortcuts(private val context: Context) {
    /** A paper as a shortcut shows it. */
    data class Entry(val id: String, val link: OpenLink, val short: String, val long: String)

    /** The paper `get_paper` answered, as the newest of the shortcuts. */
    fun opened(record: JsonElement, library: String) {
        val entry = entry(record, library) ?: return
        val shortcut = ShortcutInfoCompat.Builder(context, entry.id)
            .setShortLabel(entry.short)
            .setLongLabel(entry.long)
            .setIcon(IconCompat.createWithResource(context, R.drawable.ic_shortcut_paper))
            .setIntent(Intent(Intent.ACTION_VIEW, entry.link.address.toUri()).setClass(context, MainActivity::class.java))
            .setRank(0)
            .build()
        runCatching { ShortcutManagerCompat.pushDynamicShortcut(context, shortcut) }
    }

    /** Every paper's shortcut out: the pairing ended. */
    fun forget() {
        runCatching {
            ShortcutManagerCompat.removeAllDynamicShortcuts(context)
            val pinned = ShortcutManagerCompat.getShortcuts(context, ShortcutManagerCompat.FLAG_MATCH_PINNED).map { it.id }.filter { it.startsWith(PREFIX) }
            if (pinned.isNotEmpty()) ShortcutManagerCompat.disableShortcuts(context, pinned, context.getString(R.string.shortcut_unpaired))
        }
    }

    companion object {
        private const val PREFIX = "paper:"
        /** What a launcher has room for: the long label under a held icon, the short one where it is narrower. */
        private const val SHORT = 25
        private const val LONG = 60

        fun entry(record: JsonElement, library: String): Entry? {
            val paper = record.at("id").text
            val title = record.at("title").text.trim().replace(Regex("\\s+"), " ")
            if (library.isEmpty() || paper.isEmpty() || title.isEmpty()) return null
            val link = OpenLink(library, paper)
            return Entry(PREFIX + link.address, link, cut(title, SHORT), cut(title, LONG))
        }

        fun cut(text: String, most: Int): String =
            if (text.codePointCount(0, text.length) <= most) text
            else text.substring(0, text.offsetByCodePoints(0, most - 1)).trimEnd() + "…"
    }
}
