package com.wisp.study.android

import androidx.annotation.StringRes
import androidx.compose.runtime.mutableStateMapOf
import com.wisp.study.remote.Cut
import com.wisp.study.remote.Passage
import com.wisp.study.remote.Takes
import java.util.UUID

/**
 * What waits at a paper's question box: passages quoted (引用给助手) and pieces of pages cut out (框一块问) in its PDF, by
 * library and paper, until the question is sent or the person takes them away. Kept by the app, not by a screen: the
 * reader puts them here and the paper's conversation, opened next or already beside it, shows them as chips. Nothing is
 * put here but by the person's own action; a selection alone is not.
 */
class Quoting {
    /** A chip at the box: a passage or a cut, never both. */
    class Chip(val passage: Passage? = null, val cut: Cut? = null, val id: String = UUID.randomUUID().toString())

    private val held = mutableStateMapOf<String, List<Chip>>()

    fun chips(library: String, paper: String): List<Chip> = held[key(library, paper)] ?: emptyList()

    /** Puts a chip at the paper's box; why not (a text of the app) when it holds as many of its kind as a question takes. */
    @StringRes
    fun add(chip: Chip, library: String, paper: String, takes: Takes): Int? {
        val key = key(library, paper)
        val chips = held[key] ?: emptyList()
        chip.passage?.let { passage ->
            if (chips.any { it.passage == passage }) return null
            if (chips.count { it.passage != null } >= takes.quotes) return R.string.quote_too_many
            if (passage.text.length > takes.quoteChars) return R.string.quote_too_long
        }
        chip.cut?.let { cut ->
            if (chips.count { it.cut != null } >= takes.pictures) return R.string.cut_too_many
            if (chips.sumOf { it.cut?.bytes?.size ?: 0 } + cut.bytes.size > takes.pictureBytes) return R.string.cut_too_large
        }
        held[key] = chips + chip
        return null
    }

    fun remove(id: String, library: String, paper: String) {
        val key = key(library, paper)
        val left = (held[key] ?: return).filter { it.id != id }
        if (left.isEmpty()) held.remove(key) else held[key] = left
    }

    /** The chips sent with a question: they leave the box. */
    fun take(library: String, paper: String): List<Chip> = held.remove(key(library, paper)) ?: emptyList()

    fun forget() = held.clear()

    private fun key(library: String, paper: String) = "$library/$paper"
}

val List<Quoting.Chip>.passages: List<Passage> get() = mapNotNull { it.passage }
val List<Quoting.Chip>.cuts: List<Cut> get() = mapNotNull { it.cut }
