package com.wisp.study.android

/**
 * What another app hands over, read without Android's types so that it is tested on the JVM: a text (a page's title
 * and address, a DOI), files (a PDF sent in a chat, a file of references), or a `wisp-study://` link. docs/dev/mobile.md,
 * "待发箱 and what is shared in".
 */
object Sharing {
    enum class What { NONE, LINK, TEXT, FILES }

    /**
     * What an intent brings: [action] and [type] as it has them, [scheme] its data's (`ACTION_VIEW`), [streams] how
     * many `EXTRA_STREAM`s it carries, [text] its `EXTRA_TEXT`.
     */
    fun what(action: String?, type: String?, scheme: String?, streams: Int, text: String?): What = when (action) {
        VIEW -> when (scheme) {
            "wisp-study" -> What.LINK
            "content", "file" -> What.FILES
            else -> What.NONE
        }
        // A file of references is often shared as `text/plain` with a stream: the file is what was meant.
        SEND, SEND_MULTIPLE -> when {
            streams > 0 -> What.FILES
            !text.isNullOrBlank() && (type == null || type.startsWith("text/")) -> What.TEXT
            else -> What.NONE
        }
        else -> What.NONE
    }

    /** The text of a share: its subject and its text, a subject the text already holds not said twice. */
    fun text(subject: String?, text: String?): String {
        val parts = listOfNotNull(subject, text).map { it.trim() }.filter { it.isNotEmpty() }.distinct()
        return if (parts.size == 2 && parts[1].contains(parts[0])) parts[1] else parts.joinToString("\n")
    }

    /**
     * The name a shared file is kept and sent under: the name the other app gave it, else the last part of its path,
     * with `.pdf` added to a PDF named without it (微信 names some files by a number).
     */
    fun name(display: String?, path: String?, pdf: Boolean): String {
        val given = display?.trim()?.takeIf { it.isNotEmpty() } ?: path?.substringAfterLast('/')?.trim()?.takeIf { it.isNotEmpty() } ?: "file"
        // A name never carries a folder: it becomes the title the computer shows when nothing better is known.
        val plain = given.substringAfterLast('/').substringAfterLast('\\')
        return if (pdf && !plain.lowercase().endsWith(".pdf")) "$plain.pdf" else plain
    }

    private val ADDRESS = Regex("""https?://[^\s<>"'，。；、“”‘’（）【】]+""", RegexOption.IGNORE_CASE)
    private val DOI = Regex("""\b10\.\d{4,9}/[^\s"'<>，。；、“”]+""")

    /** What a clipboard's text offers to add: the first web address in it, else a DOI; null for neither. */
    fun link(text: String?): String? {
        if (text.isNullOrBlank() || text.length > 4000) return null
        ADDRESS.find(text)?.let { return it.value.trimEnd('.', ',', ';', ':', ')', ']', '!', '?') }
        return DOI.find(text)?.value?.trimEnd('.', ',', ';', ':', ')', ']')
    }

    /** The kinds of files the picker of the add sheet offers: PDFs, files of references, and what may be one. */
    val PICKED = arrayOf(
        "application/pdf", "application/x-research-info-systems", "application/x-bibtex", "text/x-bibtex", "application/x-endnote-refer",
        "application/xml", "text/xml", "text/plain", "application/octet-stream",
    )

    const val VIEW = "android.intent.action.VIEW"
    const val SEND = "android.intent.action.SEND"
    const val SEND_MULTIPLE = "android.intent.action.SEND_MULTIPLE"
}
