package com.wisp.study.android

import com.wisp.study.android.Sharing.What
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What another app hands over becomes: a text, files, a link of the app's own, or nothing for it. */
class SharingTest {
    @Test
    fun anIntentIsReadAsWhatItBrings() {
        // A browser's page: its title and address.
        assertEquals(What.TEXT, Sharing.what(Sharing.SEND, "text/plain", null, 0, "Title https://example.org/paper"))
        // A PDF sent from a chat, several at once, a file of references shared as text with a stream.
        assertEquals(What.FILES, Sharing.what(Sharing.SEND, "application/pdf", null, 1, null))
        assertEquals(What.FILES, Sharing.what(Sharing.SEND_MULTIPLE, "*/*", null, 3, null))
        assertEquals(What.FILES, Sharing.what(Sharing.SEND, "text/plain", null, 1, "savedrecs.ris"))
        // 「用其他应用打开」: a content address; the app's own links; a web page is not this app's.
        assertEquals(What.FILES, Sharing.what(Sharing.VIEW, "application/pdf", "content", 0, null))
        assertEquals(What.LINK, Sharing.what(Sharing.VIEW, null, "wisp-study", 0, null))
        assertEquals(What.NONE, Sharing.what(Sharing.VIEW, null, "https", 0, null))
        // Nothing to add: an empty text, or an image with no stream.
        assertEquals(What.NONE, Sharing.what(Sharing.SEND, "text/plain", null, 0, "  "))
        assertEquals(What.NONE, Sharing.what(Sharing.SEND, "image/png", null, 0, "caption"))
        assertEquals(What.NONE, Sharing.what("android.intent.action.MAIN", null, null, 0, null))
    }

    @Test
    fun aSubjectTheTextHoldsIsNotSaidTwice() {
        assertEquals("Attention https://arxiv.org/abs/1706.03762", Sharing.text("Attention", "Attention https://arxiv.org/abs/1706.03762"))
        assertEquals("Attention\nhttps://arxiv.org/abs/1706.03762", Sharing.text("Attention", "https://arxiv.org/abs/1706.03762"))
        assertEquals("10.1/x", Sharing.text(null, " 10.1/x "))
        assertEquals("", Sharing.text(null, null))
    }

    @Test
    fun aSharedFileIsNamedAsItCame() {
        assertEquals("Smith 2024.pdf", Sharing.name("Smith 2024.pdf", "/document/42", pdf = true))
        // 微信 names some files by a number; a PDF gets its ending.
        assertEquals("1702301234.pdf", Sharing.name(null, "/storage/emulated/0/Download/WeiXin/1702301234", pdf = true))
        assertEquals("refs.ris", Sharing.name("  ", "refs.ris", pdf = false))
        assertEquals("evil.ris", Sharing.name("../../evil.ris", null, pdf = false))
        assertEquals("file", Sharing.name(null, null, pdf = false))
    }

    @Test
    fun theClipboardOffersAnAddressOrADoi() {
        assertEquals("https://mp.weixin.qq.com/s/AbC-123_x", Sharing.link("https://mp.weixin.qq.com/s/AbC-123_x"))
        assertEquals("https://doi.org/10.1038/s41586-020-2649-2", Sharing.link("见 https://doi.org/10.1038/s41586-020-2649-2。"))
        assertEquals("https://example.org/a", Sharing.link("(https://example.org/a)."))
        assertEquals("10.1016/j.molp.2019.04.004", Sharing.link("doi: 10.1016/j.molp.2019.04.004."))
        assertNull(Sharing.link("今天开会"))
        assertNull(Sharing.link(null))
        assertNull(Sharing.link("x".repeat(5000) + " https://example.org"))
    }
}
