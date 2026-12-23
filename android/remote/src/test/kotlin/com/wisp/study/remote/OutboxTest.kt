package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoOutbox
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.SecureRandom

/** The 待发箱: what is kept, the order it goes in, its states, and a file sent as `put` parts. */
class OutboxTest {
    private val root = kotlin.io.path.createTempDirectory("outbox").toFile()
    private var now = 1_000_000_000_000L
    private val room = "a".repeat(32)

    @After
    fun tearDown() { root.deleteRecursively() }

    private fun outbox(room: String = this.room) = Outbox(File(root, room), clock = { now })

    private fun file(bytes: ByteArray, name: String = "shared"): File = File(root, "incoming-$name-${randomHex(4)}").also { it.writeBytes(bytes) }

    private fun bytes(size: Int) = ByteArray(size).also(SecureRandom()::nextBytes)

    /**
     * A computer as the outbox meets it: `add` answers [addAnswer] (by default the paper added), `put` writes a part only
     * at what it holds and takes the whole in once it came and its hash matched. [away] makes every request fail as an
     * away computer's does.
     */
    private class Computer : Peer {
        override val isDemo = false
        val asked = mutableListOf<String>()
        val parts = mutableListOf<PutPart>()
        val uploads = HashMap<String, ByteArrayOutputStream>()
        val taken = HashMap<String, Int>()
        var away = false
        var addAnswer: (String) -> JsonObject = { text -> jsonOf("outcome" to "added", "paperId" to "P-$text", "title" to "Title of $text", "pdf" to "saved") }
        var addError: PeerError? = null

        val articles = mutableListOf<ArticleRead?>()
        val keepings = mutableListOf<Keeping?>()

        override suspend fun add(library: String, text: String, id: String, article: ArticleRead?, keeping: Keeping?): Added {
            asked += "add $id $text"
            articles += article
            keepings += keeping
            if (away) throw PeerError(PeerError.Code.AWAY)
            addError?.let { throw it }
            return Added.of(addAnswer(text))
        }

        /** A computer of before 收这一页: a web page refused once it is all there, and the refusal kept by the upload's id. */
        var takesPages = true
        val pages = mutableListOf<Pair<String, String>>()

        override suspend fun put(upload: String, library: String, name: String, part: PutPart, bytes: ByteArray, page: String, tag: String): Put {
            asked += "put $upload ${part.from} ${part.size}"
            if (away) throw PeerError(PeerError.Code.AWAY)
            pages += page to tag
            if (!takesPages && name.endsWith(".html") && (part.last || upload in taken)) { taken[upload] = 1; throw PeerError(PeerError.Code.REFUSED) }
            parts += part
            val held = uploads.getOrPut(upload) { ByteArrayOutputStream() }
            if (part.from == held.size().toLong()) held.write(bytes)
            if (part.last && held.size().toLong() == part.total) {
                if (sha256Hex(held.toByteArray()) != part.sha256) { uploads.remove(upload); throw PeerError(PeerError.Code.FAILED, "文件在路上坏了。") }
                taken[upload] = (taken[upload] ?: 0) + 1
                return Put.Taken(Added.of(jsonOf("outcome" to "added", "paperId" to "P-file", "title" to name.removeSuffix(".pdf"), "pdf" to "had", "kind" to "pdf")))
            }
            return Put.Have(held.size().toLong())
        }

        override suspend fun hello() = throw UnsupportedOperationException()
        override suspend fun call(tool: String, args: JsonObject) = throw UnsupportedOperationException()
        override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = throw UnsupportedOperationException()
        override fun ask(question: Question) = throw UnsupportedOperationException()
        override suspend fun stop(ask: String) {}
        override fun presence(): Flow<Presence> = flowOf(Presence.HERE)
        override suspend fun unpair() {}
    }

    private fun test(body: suspend () -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    @Test
    fun itemsAreKeptAndReadBack() {
        val box = outbox()
        val text = box.addText("L-1", "大语言模型", "  Attention Is All You Need https://arxiv.org/abs/1706.03762  ")
        val data = bytes(1000)
        val source = file(data)
        val pdf = box.addFile("L-2", "植物根尖单细胞", "root.pdf", source)
        assertFalse(source.exists())
        assertArrayEquals(data, box.fileOf(pdf.id)!!.readBytes())
        assertEquals(sha256Hex(data), pdf.sha256)
        assertEquals(1000L, pdf.size)
        assertEquals(32, text.id.length)
        assertEquals("Attention Is All You Need https://arxiv.org/abs/1706.03762", text.text)
        assertEquals("Attention Is All You Need https://arxiv.org/abs/1706.03762", text.shown)
        assertEquals("root.pdf", pdf.shown)

        val again = outbox()
        assertEquals(listOf(text, pdf), again.items.value)
        assertEquals(2, again.openCount)
        assertEquals(2, again.dueCount)
    }

    @Test
    fun anArticleKeptWholeAndATagGoWithTheAddAndAreKeptWithTheItem() = test {
        val box = outbox()
        val page = box.addText("L-1", "收集", "https://blog.example.org/roots", keeping = Keeping(whole = true, tag = " 知识库 "))
        val plain = box.addText("L-1", "收集", "10.1000/plain", keeping = Keeping())
        assertEquals(Keeping(whole = true, tag = "知识库"), page.keeping)
        assertEquals(null, plain.keeping)
        assertEquals(page.keeping, outbox()[page.id]?.keeping)
        val computer = Computer()
        computer.addAnswer = { text ->
            if (text.startsWith("https")) jsonOf("outcome" to "added", "paperId" to "P-A", "title" to "讲根的文章", "kind" to "article", "whole" to true, "tag" to "知识库",
                "papers" to listOf(mapOf("outcome" to "added", "paperId" to "P-1", "title" to "Roots")), "article" to mapOf("title" to "讲根的文章", "site" to "博客"))
            else jsonOf("outcome" to "added", "paperId" to "P-$text", "title" to text)
        }
        box.deliver(computer)
        assertEquals(listOf(Keeping(whole = true, tag = "知识库"), null), computer.keepings)
        val added = box[page.id]!!.answer!!
        assertTrue(added.whole)
        assertEquals("知识库", added.tag)
        assertEquals(listOf("P-1"), added.papers.map { it.paperId })
        assertTrue(Keeping.holdsPage("看看 https://blog.example.org/roots"))
        assertFalse(Keeping.holdsPage("https://doi.org/10.1000/x"))
        assertFalse(Keeping.holdsPage("https://pubmed.ncbi.nlm.nih.gov/32939066/"))
        assertFalse(Keeping.holdsPage("10.1000/x"))
    }

    private val dialog = "<!DOCTYPE html>\n<html><body><main><h2>一篇精读</h2><p>正文</p></main></body></html>"

    private fun shown(title: String = "一篇/精读：上", url: String = "https://blog.example.org/2026") = ShownPage(url, dialog, ArticleRead(title, "博客", "2026-12-01", "正文", listOf("https://doi.org/10.1/x")))

    @Test
    fun aPageKeptAsItIsShownIsReadBackAndGoesWithItsAddressAndTag() = test {
        val box = outbox()
        val item = box.addPage("L-1", "收集", shown(), tag = " 综述 ")
        assertEquals("一篇 精读：上.html", item.name)
        assertEquals("一篇/精读：上", item.shown)
        assertEquals("https://blog.example.org/2026", item.page)
        assertEquals(dialog, box.fileOf(item.id)!!.readText())
        // Ready without the computer or the phone reading its address, and the page itself is not in the list's file.
        assertFalse(item.needsReading)
        assertTrue(item.ready)
        assertEquals(item, outbox()[item.id])
        assertFalse(File(File(root, room), "items.json").readText().contains("DOCTYPE"))
        val computer = Computer()
        box.deliver(computer)
        assertArrayEquals(dialog.toByteArray(), computer.uploads[item.id]!!.toByteArray())
        assertEquals(setOf("https://blog.example.org/2026" to "综述"), computer.pages.toSet())
        assertEquals(2, computer.pages.size)
        assertEquals(OutboxItem.State.DONE, box[item.id]!!.state)
        assertFalse(box.fileOf(item.id)!!.exists())
        // A file goes without either.
        computer.pages.clear()
        box.addFile("L-1", "收集", "a.pdf", file(bytes(10)))
        box.deliver(computer)
        assertEquals(setOf("" to ""), computer.pages.toSet())
    }

    @Test
    fun aComputerThatTakesNoPageIsSentItsWords() = test {
        val box = outbox()
        val item = box.addPage("L-1", "收集", shown(), tag = "综述")
        val computer = Computer().apply { takesPages = false; addError = PeerError(PeerError.Code.BUSY) }
        assertTrue(box.deliver(computer).isEmpty())
        assertEquals(OutboxItem.State.FAILED, box[item.id]!!.state)
        computer.addError = null
        assertEquals(listOf(item.id), box.deliver(computer).map { it.id })
        // By the same id both times, which is not the upload's.
        assertEquals(List(2) { "add ${item.id.reversed()} https://blog.example.org/2026" }, computer.asked.filter { it.startsWith("add") })
        assertEquals(Keeping(whole = true, tag = "综述"), computer.keepings.last())
        assertEquals("正文", computer.articles.last()!!.text)
        assertEquals(OutboxItem.State.DONE, box[item.id]!!.state)
    }

    @Test
    fun whatThePagesScriptGives() {
        assertTrue(ShownPage.waits(parseJson("{\"wait\":true}")))
        val json = { check: Boolean, text: String -> jsonOf("title" to "题", "site" to "站", "date" to "", "url" to "https://a.example/x", "html" to "<p>字</p>", "text" to text, "links" to listOf("https://b.example/"), "over" to true, "check" to check) }
        val page = ShownPage.of(json(false, "字"))!!
        assertFalse(ShownPage.waits(json(false, "字")))
        assertEquals(listOf("https://a.example/x", "<p>字</p>", "题", "题.html"), listOf(page.url, page.html, page.article.title, page.name))
        assertEquals("a.example.html", page.copy(article = page.article.copy(title = "")).name)
        assertNull(ShownPage.of(json(true, "字")))
        assertNull(ShownPage.of(json(false, "  ")))
        assertNull(ShownPage.of(null))
        assertEquals("https://a.example/x", Keeping.pageToOpen("看看 https://a.example/x."))
        assertEquals("https://a.example/x", Keeping.pageToOpen("https://doi.org/10.1/x https://a.example/x"))
        assertNull(Keeping.pageToOpen("https://mp.weixin.qq.com/s/abc"))
        assertNull(Keeping.pageToOpen("https://doi.org/10.1/x"))
    }

    @Test
    fun anItemOnItsWayWhenTheAppStoppedWaitsAgain() {
        val folder = File(root, room).also { it.mkdirs() }
        val item = OutboxItem("b".repeat(32), "L-1", "库", text = "10.1/x", atMs = now, state = OutboxItem.State.SENDING, tries = 1)
        File(folder, "items.json").writeText(kotlinx.serialization.json.JsonArray(listOf(item.json())).encoded())
        val read = outbox().items.value.single()
        assertEquals(OutboxItem.State.WAITING, read.state)
        assertEquals(item.id, read.id)
    }

    @Test
    fun twoPairingsKeepTheirOwn() {
        val one = outbox("1".repeat(32))
        val two = outbox("2".repeat(32))
        one.addText("L", "库", "10.1/one")
        two.addText("L", "库", "10.1/two")
        assertEquals(listOf("10.1/one"), outbox("1".repeat(32)).items.value.map { it.text })
        assertEquals(listOf("10.1/two"), outbox("2".repeat(32)).items.value.map { it.text })
        one.forget()
        assertTrue(outbox("1".repeat(32)).items.value.isEmpty())
        assertEquals(1, outbox("2".repeat(32)).items.value.size)
    }

    @Test
    fun deliveredInOrderOneAtATimeWithTheirOwnIds() = test {
        val box = outbox()
        val first = box.addText("L", "库", "10.1/a")
        val file = box.addFile("L", "库", "b.pdf", file("%PDF-1.7 b".toByteArray()))
        val third = box.addText("L", "库", "10.1/c")
        val computer = Computer()
        val done = box.deliver(computer)
        assertEquals(listOf(first.id, file.id, third.id), done.map { it.id })
        assertEquals("add ${first.id} 10.1/a", computer.asked.first())
        assertEquals("add ${third.id} 10.1/c", computer.asked.last())
        assertTrue(computer.asked.filter { it.startsWith("put") }.all { it.startsWith("put ${file.id} ") })
        assertTrue(box.items.value.all { it.state == OutboxItem.State.DONE })
        assertEquals("Title of 10.1/a", box[first.id]!!.shown)
        assertEquals(Added.Outcome.ADDED, box[first.id]!!.answer!!.outcome)
        // The file's bytes are let go once the computer took it.
        assertFalse(box.fileOf(file.id)!!.exists())
        assertEquals(0, box.openCount)
        // Read back done, with what the computer answered.
        assertEquals("P-10.1/c", outbox()[third.id]!!.answer!!.paperId)
        assertTrue(box.deliver(computer).isEmpty())
    }

    @Test
    fun anAwayComputerLeavesItWaitingAndTheIdIsKept() = test {
        val box = outbox()
        val first = box.addText("L", "库", "10.1/a")
        box.addText("L", "库", "10.1/b")
        val computer = Computer().apply { away = true }
        assertTrue(box.deliver(computer).isEmpty())
        // Only the first was tried; it waits, its attempt not counted.
        assertEquals(listOf("add ${first.id} 10.1/a"), computer.asked)
        assertEquals(OutboxItem.State.WAITING, box[first.id]!!.state)
        assertEquals(0, box[first.id]!!.tries)
        computer.away = false
        assertEquals(2, box.deliver(computer).size)
        assertEquals("add ${first.id} 10.1/a", computer.asked[1])
    }

    @Test
    fun whatMayPassIsTriedAgainWithTheSameIdAndThenWaitsForAHand() = test {
        val box = outbox()
        val item = box.addText("L", "库", "https://example.org/post/x")
        val computer = Computer().apply { addAnswer = { jsonOf("outcome" to "failed", "reason" to "网页要求验证：环境异常。") } }
        box.deliver(computer)
        assertEquals(OutboxItem.State.FAILED, box[item.id]!!.state)
        assertEquals("网页要求验证：环境异常。", box[item.id]!!.answer!!.reason)
        assertTrue(box[item.id]!!.due)
        repeat(Outbox.AUTO_TRIES) { box.deliver(computer) }
        assertEquals(Outbox.AUTO_TRIES, box[item.id]!!.tries)
        assertFalse(box[item.id]!!.due)
        assertEquals(Outbox.AUTO_TRIES, computer.asked.size)
        assertTrue(computer.asked.all { it == "add ${item.id} https://example.org/post/x" })
        // 再试一次: due again, the same id.
        box.retry(item.id)
        assertEquals(OutboxItem.State.WAITING, box[item.id]!!.state)
        computer.addAnswer = { jsonOf("outcome" to "added", "kind" to "article", "title" to "一篇文章", "article" to mapOf("title" to "一篇文章", "site" to "某公众号")) }
        assertEquals(1, box.deliver(computer).size)
        assertEquals("add ${item.id} https://example.org/post/x", computer.asked.last())
        assertEquals("article", box[item.id]!!.answer!!.kind)
    }

    @Test
    fun whatTheComputerDidNotTakeIsNotSentAgain() = test {
        val box = outbox()
        val words = box.addText("L", "库", "just some words")
        val references = box.addFile("L", "库", "x.ris", file("TY  - JOUR\nER  -\n".toByteArray()))
        val computer = Computer().apply { addAnswer = { jsonOf("outcome" to "not_recognised", "reason" to "没有认出要添加的文献。") } }
        box.deliver(computer)
        assertEquals(OutboxItem.State.UNREAD, box[words.id]!!.state)
        assertEquals(OutboxItem.State.DONE, box[references.id]!!.state)
        val second = box.addText("L", "库", "10.1/x")
        computer.addError = PeerError(PeerError.Code.REFUSED, "这台电脑上的 Wisp Study 不认识请求「add」。")
        box.deliver(computer)
        assertEquals(OutboxItem.State.UNREAD, box[second.id]!!.state)
        assertEquals("这台电脑上的 Wisp Study 不认识请求「add」。", box[second.id]!!.error!!.said)
        assertEquals(PeerError.Code.REFUSED, outbox()[second.id]!!.error!!.code)
        val asked = computer.asked.size
        box.deliver(computer)
        assertEquals(asked, computer.asked.size)
        // Not done: counted on the shelf until taken off or pruned.
        assertEquals(2, box.openCount)
        assertTrue(box.remove(words.id))
        assertNull(box[words.id])
    }

    @Test
    fun aFileGoesInPartsAfterAProbeAndResumesFromWhatTheComputerHas() = test {
        val box = outbox()
        val data = bytes(RelayPeer.PART_MOST * 3)
        val item = box.addFile("L", "库", "big.pdf", file(data))
        val computer = Computer()
        // An earlier attempt left part of it on the computer.
        computer.uploads[item.id] = ByteArrayOutputStream().apply { write(data, 0, 300_000) }
        val done = box.deliver(computer)
        assertEquals(1, done.size)
        val parts = computer.parts
        assertEquals(PutPart(0, 0, data.size.toLong(), sha256Hex(data), false), parts[0])
        assertEquals(300_000L, parts[1].from)
        assertEquals(RelayPeer.PART_MOST.toLong(), parts[1].size)
        assertFalse(parts[1].last)
        assertEquals(300_000L + RelayPeer.PART_MOST, parts[2].from)
        assertTrue(parts[2].last)
        assertEquals(data.size.toLong(), parts[2].from + parts[2].size)
        assertEquals(3, parts.size)
        assertArrayEquals(data, computer.uploads[item.id]!!.toByteArray())
        assertEquals(1, computer.taken[item.id])
        assertEquals(data.size.toLong(), box[item.id]!!.sent)
        assertEquals("pdf", box[item.id]!!.answer!!.kind)
    }

    @Test
    fun aFileBrokenOnTheWayIsSentAgainWhole() = test {
        val box = outbox()
        val data = bytes(5000)
        val item = box.addFile("L", "库", "a.pdf", file(data))
        // The computer holds other bytes than these: the hash does not match, it drops them, and says so.
        val computer = Computer()
        computer.uploads[item.id] = ByteArrayOutputStream().apply { write(ByteArray(10)) }
        box.deliver(computer)
        assertEquals(OutboxItem.State.FAILED, box[item.id]!!.state)
        assertTrue(box.fileOf(item.id)!!.exists())
        box.deliver(computer)
        assertEquals(OutboxItem.State.DONE, box[item.id]!!.state)
        assertArrayEquals(data, computer.uploads[item.id]!!.toByteArray())
    }

    @Test
    fun aComputerThatStopsTakingPartsFailsTheUpload() = test {
        val box = outbox()
        val item = box.addFile("L", "库", "a.pdf", file(bytes(1000)))
        val stuck = object : Peer by Computer() {
            override suspend fun put(upload: String, library: String, name: String, part: PutPart, bytes: ByteArray, page: String, tag: String): Put = Put.Have(0)
        }
        box.deliver(stuck)
        assertEquals(OutboxItem.State.FAILED, box[item.id]!!.state)
        assertEquals(PeerError.Code.BROKEN, box[item.id]!!.error!!.code)
    }

    @Test
    fun anEmptyOrTooLargeFileIsNotTaken() {
        val box = outbox()
        try {
            box.addFile("L", "库", "empty.pdf", file(ByteArray(0)))
            fail()
        } catch (e: Outbox.FileRefused) {
            assertFalse(e.tooLarge)
        }
        assertTrue(box.items.value.isEmpty())
    }

    @Test
    fun whatEndedGoesAfterSevenDays() = test {
        val box = outbox()
        val done = box.addText("L", "库", "10.1/a")
        box.deliver(Computer())
        val waiting = box.addText("L", "库", "10.1/b")
        now += Outbox.KEEP_ENDED_MS - 1000
        box.prune()
        assertNotNull(box[done.id])
        now += 2000
        box.prune()
        assertNull(box[done.id])
        // What waits stays, however long.
        assertNotNull(box[waiting.id])
        assertEquals(listOf(waiting.id), outbox().items.value.map { it.id })
    }

    @Test
    fun aWeChatArticleGoesOnlyOnceReadOnThePhoneAndWithWhatWasRead() = test {
        val box = outbox()
        val unread = box.addText("L", "库", "读博第三年 https://mp.weixin.qq.com/s/AbC_1?scene=1 来自微信")
        val doi = box.addText("L", "库", "10.1/after")
        assertTrue(unread.needsReading)
        assertEquals(listOf(unread.id), box.toRead.map { it.id })
        assertEquals(1, box.dueCount)
        val computer = Computer()
        // What waits to be read is passed over: the next goes.
        assertEquals(listOf(doi.id), box.deliver(computer).map { it.id })
        assertEquals(OutboxItem.State.WAITING, box[unread.id]!!.state)
        val read = ArticleRead("读博第三年的一点体会", "某公众号", "2024-12-10", "正文第一段\n第二段 doi:10.1/x", listOf("https://doi.org/10.1/x"))
        box.read(unread.id, read)
        // Kept with the item, read back as it was.
        assertEquals(read, outbox()[unread.id]!!.article)
        assertTrue(box.toRead.isEmpty())
        assertEquals(listOf(unread.id), box.deliver(computer).map { it.id })
        assertEquals(read, computer.articles.last())
        assertNull(computer.articles.first())
        // Read when it was added (online when shared): it goes at once.
        val readAlready = box.addText("L", "库", "https://mp.weixin.qq.com/s/other", read)
        assertFalse(readAlready.needsReading)
        assertEquals(listOf(readAlready.id), box.deliver(computer).map { it.id })
    }

    @Test
    fun whatThePageGaveIsReadAsAnArticleOrAsACheck() {
        assertEquals("https://mp.weixin.qq.com/s/AbC_1?scene=1", WeChat.address("读博第三年 https://mp.weixin.qq.com/s/AbC_1?scene=1，来自微信"))
        assertNull(WeChat.address("https://example.org/mp.weixin.qq.com"))
        assertNull(WeChat.address("10.1/x"))
        val page = jsonOf("title" to " T ", "site" to "号", "date" to "2024-12-10T00", "text" to "正文", "links" to listOf("https://doi.org/10.1/x", "javascript:;", "https://doi.org/10.1/x"), "page" to "正文")
        assertEquals(ArticleRead("T", "号", "2024-12-10", "正文", listOf("https://doi.org/10.1/x")), ArticleRead.of(page))
        assertFalse(WeChat.isCheck(page))
        assertTrue(WeChat.isCheck(jsonOf("text" to "", "page" to "")))
        assertTrue(WeChat.isCheck(jsonOf("text" to "x", "page" to "环境异常 完成验证后即可继续访问")))
        assertNull(ArticleRead.of(jsonOf("text" to "  ")))
        val answer = Added.of(jsonOf("outcome" to "added", "paperId" to "P", "title" to "Paper", "papers" to listOf(mapOf("outcome" to "added", "paperId" to "P")), "article" to mapOf("title" to "A", "site" to "S", "url" to "https://mp.weixin.qq.com/s/x")))
        assertEquals("https://mp.weixin.qq.com/s/x", answer.article!!.url)
    }

    @Test
    fun theKindOfAFileIsReadOffItsNameAndBytes() {
        assertEquals(FileKinds.Kind.PDF, FileKinds.of("anything", "%PDF-1.4\n".toByteArray()))
        assertEquals(FileKinds.Kind.PDF, FileKinds.of("x.bin", "\n\n%PDF-1.7".toByteArray()))
        assertNull(FileKinds.of("x.pdf", "<html>".toByteArray()))
        assertEquals(FileKinds.Kind.REFERENCES, FileKinds.of("savedrecs.ris", "anything".toByteArray()))
        assertEquals(FileKinds.Kind.REFERENCES, FileKinds.of("export", "TY  - JOUR\nTI  - x".toByteArray()))
        assertEquals(FileKinds.Kind.REFERENCES, FileKinds.of("refs.txt", "﻿@article{key,\n title={x}}".toByteArray()))
        assertEquals(FileKinds.Kind.REFERENCES, FileKinds.of("pubmed.txt", "PMID- 123\n".toByteArray()))
        assertEquals(FileKinds.Kind.REFERENCES, FileKinds.of("My EndNote Library.xml", "<?xml version=\"1.0\"?><xml><records>".toByteArray()))
        assertNull(FileKinds.of("notes.txt", "just notes".toByteArray()))
        assertNull(FileKinds.of("photo.jpg", byteArrayOf(-1, -40, -1)))
    }

    @Test
    fun theNewAnswersAreReadAsTheComputerSaysThem() {
        val article = Added.of(jsonOf(
            "outcome" to "added", "paperId" to "P-1", "title" to "Paper one", "pdf" to "none", "library" to "L",
            "papers" to listOf(mapOf("outcome" to "added", "paperId" to "P-1", "title" to "Paper one"), mapOf("outcome" to "held", "paperId" to "P-2", "title" to "Paper two")),
            "article" to mapOf("title" to "一篇公众号文章", "site" to "某公众号"),
        ))
        assertEquals(2, article.papers.size)
        assertEquals(Added.Outcome.HELD, article.papers[1].outcome)
        assertEquals(Added.Article("一篇公众号文章", "某公众号"), article.article)
        assertEquals("", article.kind)
        val kept = Added.of(jsonOf("outcome" to "added", "kind" to "article", "paperId" to "P-9", "title" to "一篇公众号文章", "article" to mapOf("title" to "一篇公众号文章", "site" to "某公众号")))
        assertEquals("article", kept.kind)
        assertTrue(kept.reachedLibrary)
        val references = Added.of(jsonOf("outcome" to "added", "kind" to "references", "count" to 12, "held" to 3))
        assertEquals(12, references.count)
        assertEquals(3, references.heldCount)
        assertFalse(references.inLibrary)
        assertTrue(references.reachedLibrary)
        assertEquals(Put.Have(262144), Put.of(jsonOf("have" to 262144)))
        assertEquals("pdf", (Put.of(jsonOf("outcome" to "held", "kind" to "pdf", "paperId" to "P")) as Put.Taken).added.kind)
        assertNull(Put.of(jsonOf("something" to 1)))
    }

    @Test
    fun theDemoHasTwoDoneAndOneWaitingAndSendsNothing() = test {
        val folder = File(System.getProperty("wisp.demo"))
        val fixtures = DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }
        val box = DemoOutbox.of(fixtures, "一文读懂根尖单细胞图谱", "植物科学公众号")
        val items = box.items.value
        assertEquals(listOf(OutboxItem.State.DONE, OutboxItem.State.DONE, OutboxItem.State.WAITING), items.map { it.state })
        assertTrue(items[0].answer!!.inLibrary)
        assertEquals("一文读懂根尖单细胞图谱", items[1].answer!!.article!!.title)
        assertTrue(items[1].answer!!.paperId.isNotEmpty())
        assertTrue(items[2].isFile)
        val computer = Computer()
        assertTrue(box.deliver(computer).isEmpty())
        assertTrue(computer.asked.isEmpty())
        assertEquals(OutboxItem.State.WAITING, box.items.value[2].state)
    }
}
