package com.wisp.study.android.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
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
    /** 播客 of a library, or of every library ([library] null). */
    data class Podcasts(val library: String?, val title: String) : Route()
    /** The player of a paper's podcast; [libraryName] is shown under it. */
    data class Podcast(val library: String, val paper: String, val title: String, val libraryName: String = "") : Route()
    data object Settings : Route()
    /** 待发箱: what was added on the phone, on its way to the computer. */
    data object Outbox : Route()
    /** 筛选: a library's queue, a paper at a time; [title] is the library's name. */
    data class Screening(val library: String, val title: String) : Route()

    /**
     * What a list leads to: on a large screen it stands in the pane on the right of the list (and so does everything
     * opened from it, 筛选 among them), the shelf, a library, 笔记, 播客, 历史 and 设置 on the left.
     */
    val opened: Boolean get() = this is Paper || this is Pdf || this is Assistant || this is Conversation || this is Figure || this is Podcast || this is Screening

    /** A conversation a PDF or a figure can stand beside. */
    val talk: Boolean get() = this is Assistant || this is Conversation

    /** What stands beside the screen that opened it on a third screen. */
    val sight: Boolean get() = this is Pdf || this is Figure

    /**
     * A screen that parts itself at a fold across it, what is looked at above and what is touched below (`Parted`): on a
     * phone half open on a table it has both halves, the list out of the way.
     */
    val halves: Boolean get() = this is Podcast || this is Screening
}

/**
 * A PDF or an EPUB to open: a file of a paper, at a page, with a quotation to find on it. [epub] says the file is an
 * EPUB; where [file] is empty the screen finds out which it is.
 */
data class PdfTarget(val library: String, val paper: String, val file: String, val title: String = "", val page: Int = 0, val quote: String = "", val epub: Boolean = false)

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

/**
 * How many panes the window gives the stack, one to each screen of a tri-fold phone (Huawei's Mate XT): folded one, half
 * open two (a list and what it opened), all open three (a PDF or figure in a third beside what opened it). A book-style
 * foldable and a tablet upright are given two, a tablet on its side three, by the same widths.
 */
enum class Panes { ONE, TWO, THREE }

/**
 * The stack of screens under the shelf: back goes one step. It is one stack however it is drawn: on a large screen
 * (an unfolded phone, a tablet) the entries before the first [Route.opened] one are the list on the left, of which the
 * top is shown, and from that one on the pane on the right ([Panes]).
 */
class Nav {
    val stack = mutableStateListOf(Entry(Route.Shelf))
    /** Set by the shell from the window's size, before the screens are drawn. */
    var panes = Panes.ONE

    /**
     * Set by the shell: the phone is half open on a table, its fold across the window (`Folds.line`). The panes are
     * drawn as layers, the later on top, and the window has room for two of them: with a PDF over what opened it the
     * list gives its room up, and has it again when one of the two is put away.
     */
    var layered by mutableStateOf(false)

    /** The screen the list was asked for beside, by its sign, while that screen had both halves ([Route.halves]). */
    private var listCalledFor by mutableStateOf<Entry?>(null)

    /**
     * The list on the left put away by the person, so what it opened (a PDF most of all) has the width. It comes back
     * by the same button, and by itself once nothing is open on the right.
     */
    var listHidden by mutableStateOf(false)

    /**
     * Of the two beside each other ([beside]), the one put away by the person, so the other has its room: what opened the
     * PDF, or the PDF. It stays on the stack, comes back by the same sign, and stays away while papers are opened in turn.
     */
    var underHidden by mutableStateOf(false)
    var sightHidden by mutableStateOf(false)

    /** A PDF was read beside the list when it last opened a paper: the next paper with one brings its own ([push]). */
    private var reading = false

    /** The PDF or figure beside drawn left of what opened it, the two dragged past each other by their bars. */
    var swapped by mutableStateOf(false)

    val top: Entry get() = stack.last()

    /** Where the right pane's entries begin: the first entry a list opened, or the end when nothing is open. */
    val split: Int get() = stack.indexOfFirst { it.route.opened }.let { if (it < 0) stack.size else it }

    /** The list on the left of a large screen. */
    val list: Entry get() = stack[split - 1]

    /** What stands on the right of the list, if anything. */
    val opened: Entry? get() = if (split < stack.size) top else null

    /** The entries drawn now: the top on one pane; the list, what it opened, and what stands beside that on more. */
    val visible: List<Entry> get() = when {
        panes == Panes.ONE -> listOf(top)
        beside -> listOfNotNull(list, stack[stack.size - 2].takeIf { !underHidden }, top.takeIf { !sightHidden })
        else -> listOfNotNull(list, opened)
    }

    /**
     * The list is drawn: always with nothing open; else unless the person put it away, or, in layers, there is no
     * room for it (a PDF and what opened it have the two halves, or a screen that parts itself at the fold has both).
     */
    val listShown: Boolean get() {
        val opened = opened ?: return true
        if (listHidden) return false
        if (!layered) return true
        if (beside) return underHidden || sightHidden
        return !opened.route.halves || listCalledFor === opened
    }

    /** The stack ends in a PDF or figure and the screen that opened it, whether or not the window has room for both. */
    private val paired: Boolean get() = stack.size - 2 >= split && top.route.sight

    /** A PDF or a figure opened over a paper or a conversation, drawn beside it in the third pane ([Panes.THREE]). */
    val beside: Boolean get() = panes == Panes.THREE && paired

    /**
     * [route] opened from the screen of [from]. On one pane it goes on top. With a list beside, a list goes on the
     * left (what was open on the right stays), and what a list opens takes the place of what was open on the right.
     *
     * With three panes what is opened changes what the panes show, not how they stand: beside a PDF, another paper of the
     * list brings its own PDF ([pdf]: it has one), and what the screen beside the PDF opens goes over that screen, a PDF
     * or figure in the place of the one there.
     */
    fun push(route: Route, from: Entry? = null, pdf: Boolean = false) {
        if (beside && from != null && from === stack[stack.size - 2]) {
            if (route.sight) { drop(stack.size - 1); stack.add(Entry(route)); sightHidden = false }
            else stack.add(stack.size - 1, Entry(route))
        } else if (panes == Panes.ONE || from == null || from.route.opened || stack.indexOf(from) >= split) {
            stack.add(Entry(route))
            // Opened by hand, it comes beside what it was opened from: neither is folded.
            if (route.sight) { sightHidden = false; underHidden = false }
        } else if (route.opened) {
            if (panes == Panes.THREE) openBeside(route, pdf) else { drop(split); stack.add(Entry(route)) }
        } else {
            stack.add(split, Entry(route))
        }
    }

    /** What the list opens with three panes ([push]). */
    private fun openBeside(route: Route, pdf: Boolean) {
        val shown = (opened?.route as? Route.Pdf)?.target
        reading = shown != null || (reading && opened?.route is Route.Paper)
        val three = beside && shown != null
        when {
            // The paper whose PDF is open: its record comes beside it, the PDF stays where it is read.
            route is Route.Paper && shown != null && shown.library == route.library && shown.paper == route.paper -> {
                if (stack[split].route != route || stack.size - split != 2) {
                    while (stack.size - 1 > split) stack.removeAt(split).closers.forEach { it() }
                    stack.add(split, Entry(route))
                }
                underHidden = false
            }
            route is Route.Paper -> {
                drop(split)
                stack.add(Entry(route))
                if (reading && pdf) stack.add(Entry(Route.Pdf(PdfTarget(route.library, route.paper, "", route.title))))
            }
            // A mark in a list of notes: its PDF takes the PDF's place, its paper the paper's.
            route is Route.Pdf && three -> {
                drop(split)
                stack.add(Entry(Route.Paper(route.target.library, route.target.paper, route.target.title)))
                stack.add(Entry(route))
                sightHidden = false
            }
            else -> { drop(split); stack.add(Entry(route)) }
        }
    }

    /** The entries from [at] on taken off, each stopped. */
    private fun drop(at: Int) {
        while (stack.size > at) stack.removeAt(stack.size - 1).closers.forEach { it() }
    }

    /**
     * Nothing open on the right once a step is done: the list put away comes back, for the next paper opened as well.
     * Not in [drop], which empties the right pane for a moment when a list opens another paper there.
     */
    private fun settle() {
        if (split >= stack.size) listHidden = false
        if (!paired) { underHidden = false; sightHidden = false }
        if (opened?.route !is Route.Pdf && opened?.route !is Route.Paper) reading = false
    }

    /**
     * The list put away, or brought back; only while something is open beside it. In layers a list brought back where
     * two layers stand takes the place of the one on top, the PDF, which is put away; and beside a screen that had
     * both halves it stays until another screen is opened.
     */
    fun toggleList() {
        val opened = opened
        if (opened == null) { listHidden = false; return }
        if (listShown) { listHidden = true; listCalledFor = null; return }
        listHidden = false
        listCalledFor = opened
        if (layered && beside && !underHidden && !sightHidden) sightHidden = true
    }

    /** What opened the PDF put away, or brought back. One of the two always stays. */
    fun toggleUnder() { underHidden = !underHidden; if (underHidden) sightHidden = false }

    /** The PDF or figure put away, or brought back as it was read. */
    fun toggleSight() { sightHidden = !sightHidden; if (sightHidden) underHidden = false }

    /**
     * Back from the screen of [entry]: it leaves the stack with whatever was opened over it in its pane. The list's
     * back on a large screen leaves what is open on the right as it is, and so does the back of a screen a PDF stands
     * beside, when there is another under it.
     */
    fun close(entry: Entry) {
        val at = stack.indexOf(entry)
        if (at <= 0) return
        if ((panes != Panes.ONE && at < split) || (beside && at == stack.size - 2 && at > split)) {
            stack.removeAt(at).closers.forEach { it() }
        } else {
            if (stack.drop(at).any { it.route is Route.Pdf }) reading = false
            drop(at)
        }
        settle()
    }

    /** Over whatever was open, the shelf and then [routes] (a notice opened: 接力). */
    fun reset(routes: List<Route>) {
        drop(1)
        routes.forEach { push(it) }
        settle()
    }

    /** The conversation the top screen shows, read or asked in. */
    val conversation: String? get() = when (val route = top.route) {
        is Route.Conversation -> route.id
        is Route.Assistant -> route.conversation
        else -> null
    }

    fun back(): Boolean {
        if (stack.size <= 1) return false
        // A PDF put away is not what is seen: the step back is the other's.
        close(if (beside && sightHidden) stack[stack.size - 2] else top)
        return true
    }

    /**
     * A citation touched in an answer: the paper's PDF at the page, or the paper when it names no file and no page.
     * In the third pane it takes the place of the PDF or figure open there, so going back is to what opened it.
     */
    fun open(link: OpenLink) {
        if (beside) { drop(stack.size - 1); settle() }
        when {
            link.figure.isNotEmpty() -> push(Route.Figure(link.library, link.figure))
            link.file.isNotEmpty() || link.page > 0 -> push(Route.Pdf(PdfTarget(link.library, link.paper, link.file, page = link.page, quote = link.quote)))
            else -> push(Route.Paper(link.library, link.paper, ""))
        }
    }

    /**
     * The paper's conversation opened from its PDF, where a quote or a box was put at its box (引用给助手, 框一块问). A
     * conversation of the paper under the PDF is the one: in the third pane it is already beside it, else the PDF is
     * closed to show it. With three panes a new one goes under the PDF, which stays beside it; else it goes over it.
     */
    fun talkOver(pdf: Entry, talk: Route.Assistant) {
        val at = stack.indexOf(pdf)
        if (at < 0) return
        val under = stack.getOrNull(at - 1)?.takeIf { at - 1 >= split || panes == Panes.ONE }?.route
        val same = when (under) {
            is Route.Assistant -> under.library == talk.library && under.paper == talk.paper
            is Route.Conversation -> under.library == talk.library && under.paper == talk.paper
            else -> false
        }
        when {
            same && panes == Panes.THREE && at == stack.size - 1 -> underHidden = false
            same -> { drop(at); settle() }
            panes == Panes.THREE && at == stack.size - 1 && pdf.route.opened -> { stack.add(at, Entry(talk)); underHidden = false }
            else -> stack.add(Entry(talk))
        }
    }
}
