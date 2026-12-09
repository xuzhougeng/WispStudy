package com.wisp.study.android.ui

import androidx.compose.runtime.mutableStateListOf
import com.wisp.study.remote.OpenLink

/** Where the shelf's stack can go. */
sealed class Route {
    data object Shelf : Route()
    data class Library(val id: String, val name: String) : Route()
    data class Paper(val library: String, val paper: String, val title: String) : Route()
    data class Pdf(val target: PdfTarget) : Route()
    /** [ask] is a question sent as soon as the conversation opens (a quick question of a long press). */
    data class Assistant(val library: String, val paper: String?, val conversation: String?, val title: String, val ask: String? = null) : Route()
    data class History(val library: String, val paper: String?, val title: String) : Route()
    data class Conversation(val library: String, val id: String, val paper: String?) : Route()
    data class Figure(val library: String, val figure: String) : Route()
    /** 笔记 of a library ([paper] null), of a paper, or of every library ([library] null); [kind] chosen at first. */
    data class Notes(val library: String?, val paper: String?, val title: String, val kind: String? = null) : Route()
    data object Settings : Route()
}

/** A PDF to open: a file of a paper, at a page, with a quotation to find on it. */
data class PdfTarget(val library: String, val paper: String, val file: String, val title: String = "", val page: Int = 0, val quote: String = "")

/**
 * One screen on the stack and what it has loaded, kept while it is on the stack so that going back shows it as it
 * was (its list, where it was scrolled) and does not ask the computer again.
 */
class Entry(val route: Route) {
    val kept = HashMap<String, Any>()
    /** What the screen runs that outlives its being drawn (an answer coming in), stopped when it leaves the stack. */
    val closers = mutableListOf<() -> Unit>()

    @Suppress("UNCHECKED_CAST")
    fun <T : Any> keep(key: String, make: () -> T): T = kept.getOrPut(key, make) as T
}

/** The stack of screens under the shelf: back goes one step. */
class Nav {
    val stack = mutableStateListOf(Entry(Route.Shelf))

    val top: Entry get() = stack.last()

    fun push(route: Route) { stack.add(Entry(route)) }

    /** Over whatever was open, the shelf and then [routes] (a notice opened: 接力). */
    fun reset(routes: List<Route>) {
        while (stack.size > 1) stack.removeAt(stack.size - 1).closers.forEach { it() }
        routes.forEach(::push)
    }

    /** The conversation the top screen shows, read or asked in. */
    val conversation: String? get() = when (val route = top.route) {
        is Route.Conversation -> route.id
        is Route.Assistant -> route.conversation
        else -> null
    }

    fun back(): Boolean {
        if (stack.size <= 1) return false
        stack.removeAt(stack.size - 1).closers.forEach { it() }
        return true
    }

    /** A citation touched in an answer: the paper's PDF at the page, or the paper when it names no file and no page. */
    fun open(link: OpenLink) {
        when {
            link.figure.isNotEmpty() -> push(Route.Figure(link.library, link.figure))
            link.file.isNotEmpty() || link.page > 0 -> push(Route.Pdf(PdfTarget(link.library, link.paper, link.file, page = link.page, quote = link.quote)))
            else -> push(Route.Paper(link.library, link.paper, ""))
        }
    }
}
