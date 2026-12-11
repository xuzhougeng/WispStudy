package com.wisp.study.remote

import kotlinx.serialization.json.JsonElement

/**
 * A 公众号 article as the phone's own web view read it (docs/dev/mobile.md, "Reading an article on the phone"): 微信
 * answers no client but a browser, so the computer is sent what the phone read with the address (`add`'s `article`).
 */
data class ArticleRead(val title: String, val site: String, val date: String, val text: String, val links: List<String>) {
    fun json(): JsonElement = jsonOf("title" to title, "site" to site, "date" to date, "text" to text, "links" to links)

    companion object {
        /** What the page's script gave, or null when it has no text (a check, a page not loaded). */
        fun of(json: JsonElement?): ArticleRead? {
            val text = json.at("text").text.trim()
            if (text.isEmpty()) return null
            return ArticleRead(json.at("title").text.trim(), json.at("site").text.trim(), json.at("date").text.take(10), text, json.at("links").list.mapNotNull { it.str }.filter { it.startsWith("http") }.distinct().take(500))
        }
    }
}

/**
 * What an `add` asks besides the paper (docs/dev/mobile.md, "整篇收进来 and a tag"): [whole], an article kept as a record
 * of its own (its words its full text) even when it names papers, beside them; [tag], put on what came in.
 */
data class Keeping(val whole: Boolean = false, val tag: String = "") {
    val isEmpty: Boolean get() = !whole && tag.isBlank()
    /** Itself, trimmed, or null when it asks for nothing. */
    val asked: Keeping? get() = if (isEmpty) null else Keeping(whole, tag.trim())

    fun json(): JsonElement = jsonOf("whole" to whole, "tag" to tag)

    companion object {
        fun of(json: JsonElement?): Keeping? = if (json == null || json.isNull) null else Keeping(json.at("whole").bool ?: false, json.at("tag").text).asked

        private val ADDRESS = Regex("""https?://[^\s<>"'，。；、“”「」（）【】]+""", RegexOption.IGNORE_CASE)
        private val PAPER_HOSTS = listOf("doi.org", "ncbi.nlm.nih.gov")

        /** Whether [text] is or holds the address of a page that may be an article: a doi.org or PubMed link names a paper. */
        fun holdsPage(text: String): Boolean = ADDRESS.findAll(text).any { found ->
            val host = found.value.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore(':').lowercase()
            host.isNotEmpty() && PAPER_HOSTS.none { host == it || host.endsWith(".$it") }
        }
    }
}

/** 公众号 articles: the addresses the phone reads itself. */
object WeChat {
    private val ADDRESS = Regex("""https?://mp\.weixin\.qq\.com/[^\s<>"'，。；、“”（）【】]*""", RegexOption.IGNORE_CASE)

    /** The 公众号 article's address a text is or holds; null when it holds none. */
    fun address(text: String): String? = ADDRESS.find(text)?.value?.trimEnd('.', ',', ';', ')', ']')

    /**
     * Whether what the page's script read is a check to pass (「环境异常」, 「完成验证」) or a page with no article in it:
     * it stays on show for the person, and nothing is read from it.
     */
    fun isCheck(page: JsonElement?): Boolean {
        val all = page.at("page").text
        return page.at("text").text.isBlank() || all.contains("环境异常") || all.contains("完成验证")
    }

    /**
     * The script run in the page once it loaded: `og:title` (else the document's title), the 公众号's name (`#js_name`,
     * else the page's `var nickname`), the date (`var ct`, seconds, as `YYYY-MM-DD`), the text of `#js_content` (a
     * paragraph a line) and the `href`s in it; with the start of the page's whole text, to tell a check. A JSON text.
     */
    const val SCRIPT = """(function(){
  function meta(p){var m=document.querySelector('meta[property="'+p+'"]');return m?(m.getAttribute('content')||''):'';}
  var html=document.documentElement?document.documentElement.innerHTML:'';
  var title=meta('og:title')||document.title||'';
  var name=document.querySelector('#js_name');var site=name?(name.innerText||name.textContent||'').trim():'';
  if(!site){var n=html.match(/var nickname\s*=\s*(?:htmlDecode\()?\s*["']([^"']*)["']/);if(n)site=n[1];}
  var date='';var c=html.match(/var ct\s*=\s*["']?(\d{9,11})/);
  if(c){var d=new Date(parseInt(c[1],10)*1000);date=d.getFullYear()+'-'+('0'+(d.getMonth()+1)).slice(-2)+'-'+('0'+d.getDate()).slice(-2);}
  var body=document.querySelector('#js_content');var text='';var links=[];
  if(body){text=(body.innerText||'').trim();if(!text)text=(body.textContent||'').trim();
    var as=body.querySelectorAll('a[href]');for(var i=0;i<as.length;i++)links.push(as[i].href);}
  var page=document.body?(document.body.innerText||'').slice(0,2000):'';
  return JSON.stringify({title:title,site:site,date:date,text:text,links:links,page:page});
})()"""
}
