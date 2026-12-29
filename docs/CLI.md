# 命令行与 MCP

`wisp` 是不开窗口的入口，读写和应用同一个数据目录，应用开着时也能用。它提供的每个工具既是一个子命令，也是一个 MCP 工具，应用内的助手用的也是同一张工具表。

供外部智能体使用的完整操作说明见 [SKILL.md](../SKILL.md)，包括能力边界、PowerShell 示例、导入结果核对和 MCP 配置。给 Wisp Study 写扩展（浏览器入库工具等独立程序）时，可以依赖的约定和版本见 [写扩展](EXTENSIONS.md)。

## 建库与导入

当前 CLI / MCP 可以向**已有文献库**导入在线检索结果，流程是 `search_online` 试检索、`save_search` 保存检索式、`run_search` 执行导入；PDF 可再用 `find_pdf` 获取开放版本。

也可以完全通过 CLI 从零建库并导入本地资料：

```sh
wisp create_library --name "植物单细胞" --topic "细胞图谱与发育轨迹" --color green
# 用上一步返回的真实 id 替换 L-实际ID
wisp import_references -l L-实际ID --path references.bib
wisp import_references -l L-实际ID --path references.ris
wisp import_pdf -l L-实际ID --path paper.pdf
wisp import_pdf -l L-实际ID --path "PDF collection"
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite
wisp list_zotero_libraries --path /path/to/Zotero/zotero.sqlite
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite --zotero-library "Root Lab"
wisp import_zotero -l L-实际ID --path /path/to/Zotero/zotero.sqlite --zotero-collections "植物/根"
```

`import_pdf` 支持递归导入文件夹，子文件夹名称转为标签；EPUB 也用它导入，题目、作者等取自书里自带的信息；单个 Word（.docx）、Markdown、文本和网页（.html）文件同样可以导入，文件夹里只收 PDF 和 EPUB；`--paper-id` 可将单个文件附到已有文献。离线提取 DOI 和全文，未补全的题目用文件名，不自动联网查询元数据。已有记录保留，回收站条目跳过，相同条目的相同附件内容只保存一次；内容完全相同的文件换了名字再导入，算作已持有它的那篇文献，不新建记录。

`import_references` 按内容识别题录文件的格式（BibTeX、RIS、EndNote 的文库 `.enl`、`.enw` 和 XML、PubMed 的 `.nbib`、Web of Science、RefWorks、NoteExpress、CSL JSON）。EndNote 的 `.enl` 文库和 XML 旁边有 `.Data` 文件夹时，EndNote 为各条题录存的 PDF 一起复制进来、附到各自的文献上，结果里的 `pdfs` 写着新增和已有的数目，`missing` 列出 EndNote 记着但找不到的文件；文件夹不在旁边时有 `folderMissing`，放在一起再导入一次即可。其余格式只收题录。`import_zotero` 复用桌面的只读迁移流程，复制可访问的本地 PDF；默认导入个人库和所有群组库，`--zotero-library` 只导入其中一个（「我的文库」、群组名称，或 `list_zotero_libraries` 列出的 `id`；名称对不上时报错并列出有哪些），`--zotero-collections` 只导入其中几个分类（分类路径如 `植物/根`、名称或分类 `id`，几个时写 JSON 数组；每个含其子分类）。建议先退出 Zotero，详见 [Zotero 导入](ZOTERO.md)。这些本地导入不联网、不移动源文件。

PDF / Zotero 的 JSON 含新增、跳过、附件数量和逐项 `results`。必须检查 `failed` 和 `results[].problems`：有些记录已入库，但附件可能缺失，部分失败仍可能退出 0。PDF 的 `textless` / `textError` 表示文件已保存但未提取出文字。Zotero 附件的文本在阅读时提取。Zotero 导入有新增文献时带 `batchId`，可以用 `undo_import` 撤销；其余本地导入不生成批次号，不能这样撤销。

`--data-dir` 只选择数据根目录，建库用 `create_library`；`save_search --name` 命名的是检索式。按 DOI / PMID 建一条文献用 `add_paper`，把本机文件挂到一篇文献上用 `add_files`（见[写扩展](EXTENSIONS.md)）。旧发布包缺少新命令时需更新或从源码构建。

## 命令行

### 笔记保存与导出

桌面「我的笔记」标题右侧的「保存 / 导出」打开保存窗口，选择 Notion、[Obsidian](OBSIDIAN.md) 或本地文件后保存；已保存的页面通过同一标题栏上的 Notion 链接打开。问答页的同一入口可勾选历史问题，选后自动更新导出内容。窗口可修改本次保存的标题、展开内容预览；正文直接使用原笔记或所选问答。原文摘录、回答原有链接及提问图片会随笔记保留。

助手、CLI 和 MCP 共用这些工具：

| 工具 | 用途 |
|---|---|
| `list_note_sources` | 查询对话 ID、从 1 开始的问题序号、已保存及待确认记录 |
| `prepare_note` | 预览个人笔记与选定问答的 Markdown、图片文件名 |
| `export_note` | 写入用户指定的 `.md` 文件，并复制图片到相邻附件目录；不覆盖已有文件 |
| `save_note_to_notion` | 使用已启用并登录的官方 Notion MCP，保存到用户指定的父页面 |
| `save_note_to_obsidian` | 按桌面已配置的目录与模板写入单篇文献或选定问答，遇到冲突停止，工具不会回写本地笔记 |
| `search_obsidian` | 按词检索已授权的 Markdown 子目录，返回最多 8 个片段和相对路径 |
| `resolve_note_save` | 用户已检查 Notion 后，确认上一次写入成功或完全未写入 |

省略 `paperId` 表示文献库问答；填写时默认包含「我的笔记」，只导出问答可设 `includeNotes: false`。`conversations` 为 `[{ "id": "实际对话ID", "questions": [1, 3] }]`，省略问题序号表示该对话全部问题。`title` 和 `markdown` 可传入编辑后的草稿；其中图片文件名沿用预览结果。

```sh
wisp list_note_sources -l L-实际ID --paper-id P-实际ID
wisp prepare_note -l L-实际ID --paper-id P-实际ID
wisp export_note -l L-实际ID --paper-id P-实际ID --path "/existing/folder/note.md"
wisp save_note_to_obsidian -l L-实际ID --paper-id P-实际ID
wisp search_obsidian -l L-实际ID --query "组会 样本量"
wisp save_note_to_notion -l L-实际ID --paper-id P-实际ID --parent "用户指定的Notion父页面链接"
```

Notion 首次保存创建子页面，同一文献及父页面的后续保存只在末尾追加；文献库问答单独一页。完全相同的草稿会跳过，修改后的草稿作为新版本追加，重叠选择的不同批次目前不会逐题去重。结果不确定时不会自动重试；先核对远端内容，再通过窗口或 `resolve_note_save` 处理待确认记录。部分写入应在 Notion 整理后确认，不能标记为完全未写入。运行中的保存不能被其他进程清除记录。

Obsidian 工具不接受仓库路径或自定义正文，检索权限由桌面「笔记 → Obsidian 导出与同步」中的 AI 检索目录控制，默认关闭。保存按钮不调用模型；Agent 模式会遵循现有写入确认流程。`wisp mcp --read-only` 不提供导出、Notion 或 Obsidian 写入、保存记录核对工具。

```sh
cargo build --release -p wisp_cli       # 生成 target/release/wisp

wisp help                               # 命令一览
wisp version                            # 应用版本和对外约定的版本
wisp list_libraries
wisp list_papers -l 大语言模型 --query attention --limit 10
wisp get_paper <文献 ID>
wisp search_fulltext "10x Genomics Chromium"
wisp read_fulltext <文献 ID> --page 3
wisp read_fulltext_section <文献 ID> --section methods
wisp list_pdf_annotations --paper-id <文献 ID> --query "生长"
wisp search_fulltext --help             # 一个工具的参数
```

输出是 JSON；出错时信息写到 stderr，退出码为 1。只有一个文献库时可以省略 `-l`；`--data-dir 文件夹` 指定另一个数据目录。

## 工具

| 工具 | 用途 |
|---|---|
| `list_libraries` | 所有文献库的 ID、名称、主题和文献数量；首页上还没有建成文献库的对话不列出，也不算在「只有一个文献库时可以省略 `-l`」之内，用 ID 指定时可以访问。`openLibrary` 是窗口打开着的文献库的 ID（在首页时为 null），`openPaper` 和 `openConversation` 是在其中打开着的文献和正显示着的对话（没有时为 null） |
| `search_shelf` | 在所有文献库里按词找文献（只读）：`--queries` 是要找的词，每种说法一条（可以重复写几次 `--queries`，最多 16 条），一条里用空格隔开的几个词要同时出现，哪一条找到都算；看题目、作者、期刊、年份、摘要、标签和笔记，不读全文。`--libraries` 只在这几个库里找，`--limit` 是每个库最多列出多少篇（默认 20，最大 100）。按文献库返回 `matched`（一共找到多少）和 `found`（每篇的 `id`、题目、作者、年份、期刊、全文状态，以及找到它的那几条说法 `by`）；要读其中一篇，用它的 `id` 并把 `--library` 指向那个库 |
| `copy_papers` | 把另一个文献库里的文献复制到 `--library` 指的这个库：`--from` 是文献所在的库，`--papers` 是那边的文献 ID（可以重复写）。记录连同 PDF、附件、标注和笔记一起过来，原来的库不变；这里已有的同一篇并到已有的条目上（已有的内容不改，空着的补上），结果里 `joined` 为 true。一次从一个库复制，最多 200 篇。窗口里的助手运行前要你同意 |
| `read_conversation` | 按 ID 读一次保存下来的对话（只读），见[接着窗口里的讨论](#接着窗口里的讨论)；可用 `--questions '[3,4]'` 只读几个问题，`--max-chars` 定篇幅（默认 20000 字，最大 100000） |
| `search_conversations` | 在一个文献库保存下来的对话里找说到这些词的那几次（只读）：`--query` 一到三个词，空格分开，每个词都要在同一次对话里出现；从近到远最多 8 次，每次给出对话 ID、标题、时间、关于什么、说到这些词的那一问的序号（`question`）和那句话前后的文字（`excerpt`），再用 `read_conversation --questions` 读那一问。只找这个文献库「历史」里有的对话 |
| `find_paper` | 按 `--doi`、`--pmid` 或 `--title` 找一篇文献，文献列表、「筛选」里等待判断的（`inInbox`）和回收站里的（`inTrash`）都算，附带它已有的附件；没有时 `paper` 为 null（只读） |
| `add_paper` | 按 DOI / PMID 建一条文献，可带页面上的题录（`--title`、`--authors`、`--journal`、`--year`、`--abstract`、`--url`）：联网查到的优先，页面题录只填空白，离线时用页面题录；已有时原样返回，回收站里的只报告；新条目直接进文献列表（会改动文献库） |
| `add_files` | 把本机的一个或多个文件挂到一篇文献上：`--paper-id`，`--files` 是 JSON 数组（`path`、`kind`，可选 `name`、`note`、`url`、`source`），一次写完；同内容的文件跳过，所有 PDF 抽逐页文字，不改变筛选状态（会改动文献库） |
| `list_pdf_annotations` | 只读查询 PDF 下划线、高亮、方框、便签、截图标记（`cut`）及笔记，不按类型筛选时也列出贴在页面上的图片（`picture`，带图片文件在文献库文件夹里的相对路径 `picture`）；可按 `--paper-id`、`--resource-id`、`--page`、`--kind`、`--query` 筛选，用 `--limit`、`--offset` 分页。返回 `quote`（原文）、`note`（用户笔记）、1-based 页码、页面左上角起的点坐标 `boxes`、附件 ID 和时间；`get_paper` 的 `pdfAnnotationCount` 给出总数。内置助手与只读 MCP 也可使用 |
| `list_notes` | 只读列出一个文献库的笔记，和电脑上「笔记」页一样是一张表：文献自己的笔记，以及 PDF 上写了东西的标注（批注、高亮、下划线；没写字的方框和截图标记不算）。可按 `--paper-id`、`--kind`（`notes`、`comments`、`highlights`、`underlines`）、`--query` 筛选，用 `--limit`（默认 100，最多 500）、`--offset` 分页；返回每条的类型、文献、附件、页码、原文 `quote`、笔记 `note`、颜色和时间，以及筛类型之前各类的条数 `counts`。手机的「笔记」读的就是它；内置助手不用它（标注用 `list_pdf_annotations` 读） |
| `list_podcasts` | 只读列出一个文献库里做好的播客，最近做的在前，每篇文献一档（最新的那档）：文献的 `paperId`、题目、作者、期刊、年份，声音附件 `sound`（附件 ID `file`、字节数 `bytes`、时长 `seconds`、做好的时间 `at`）和对话稿附件的 ID `script`。可按 `--paper-id` 筛选，`--limit`（默认 100，最多 500；0 只要 `total`）、`--offset` 分页。声音是 WAV（16 位单声道 PCM，24000 Hz）。手机的「播客」读的就是它；内置助手不用它 |
| `read_podcast` | 只读：一篇文献（`--paper-id`）最新一档播客的对话稿，一轮一条：`host`（0 女主持小星，1 男主持阿潮）、`name`、`text`，以及这一轮在声音里大约从第几秒到第几秒（`start`、`end`；声音里没有标记，按字数和换人时的停顿估出来）；也带着 `list_podcasts` 的那些字段。手机播放时用它让对话稿跟着声音走 |
| `read_book` | 只读：一篇文献的 EPUB（没有时是 Word、Markdown、文本或网页正文）读成的内容（`--paper-id`，几个 EPUB 时用 `--resource-id` 指定），手机上读书用的就是它：每一段的文字和样式、目录、每一页从第几段开始。整本书一次给出，可能有几 MB；只要文字用 `read_fulltext` |
| `read_pdf_translation` | 只读：电脑上「对照译文」已经译好的一份 PDF（`--paper-id`，`--file-id` 省略时是这篇的全文 PDF）的译文，一段一条：页码 `page`、这段在页上的位置 `rect`（`[左, 上, 右, 下]`，从页的左上角量起，单位是点）、原文的字号 `size`、是不是标题 `heading`、译文 `text`；还有一共几段 `paragraphs`、译好了几段 `translated`。没译过的段不在里面，这里也不会去译。手机的「对照译文」读的就是它；内置助手不用它 |
| `create_citing_library` | 把引用一篇文献的文献建成新文献库（`--library`、`--paperId`）：按 `list_citing` 的办法取 `--limit` 篇（默认 100，最多 1000，`--order cited|newest`），连同这篇文献本身放进新库的文献列表，只有题录。`--name` 省略时是「引用：题目」。返回新库 ID；原来的文献库不变 |
| `create_library` | 新建文献库；`--name` 必填，`--topic`、`--color` 可选（`blue`、`green` 等自带的颜色，或 `#RRGGBB`），返回新库 ID（会创建文件和数据库） |
| `export_library` | 把整个文献库导出为 `.wispstudy` 文件，`--path` 必填，已有文件不覆盖；`--attachments false` 不带 PDF 等附件 |
| `import_library` | 把另一个 Wisp Study 导出的 `.wispstudy` 文件（或改名前的 `.wisppaper` 文件）导入为新文献库，`--path` 必填（会创建文件和数据库） |
| `import_pdf` | 复制本地 PDF、EPUB、Word、Markdown、文本、网页文件，或递归导入文件夹（只收其中的 PDF 和 EPUB），`--path` 必填；单文件可用 `--paper-id` 附到已有条目（会改动文献库） |
| `import_references` | 导入本地的题录文件（BibTeX、RIS、EndNote、PubMed 等），`--path` 必填，按内容识别格式（会改动文献库） |
| `import_zotero` | 从本机 `zotero.sqlite` 迁移文献、笔记、标签和 PDF，`--path` 必填；`--zotero-library` 只导入其中一个文献库，`--zotero-collections` 只导入其中几个分类（会改动目标文献库） |
| `list_zotero_libraries` | 列出本机 `zotero.sqlite` 里的个人库和群组库，各有 `id`、名称和会导入的条目数；以及各文献库的分类（`collections`：`id`、`path`、所属文献库 `library` 和含子分类的条目数），`--path` 必填（只读） |
| `library_status` | 一个库的概况：各状态的数量、自定义词条、状态值的显示名称 |
| `list_papers` | 搜索、筛选、翻页；规则与界面上的列表相同。默认给前 50 篇的简要记录（作者三位以上只写第一位加「等」，`authorCount` 是人数；后面还有时 `next` 是接着读的 `--offset`）：`--all` 给出全部，`--limit` 没有上限（`--limit 0` 只要总数），`--include` 点名每篇另外带上什么（`authors` 全部作者、`abstract` 摘要、`notes` 笔记、`fields` 词条，以及全文的一个部分 `introduction`、`methods`、`results`、`discussion`、`other`、`legends`；几项用逗号隔开，如 `--include authors,abstract`）。`--author` 只看作者（姓名先后、连字符、大小写不拘，`Zhou-Geng Xu`、`Xu ZG` 是同一个人），`--journal` 是刊名整个相同（`Cell` 不含 `Plant Cell`，缩写也认）。年份可以是区间（`--year-from 2020 --year-to 2026`，只给一头也可以），期刊可以按影响因子（`--min-impact 10`）和分区（`--zone cas:2` 是中科院 1–2 区，`xr:1` 新锐 1 区，`jcr:1` JCR Q1）筛 |
| `mind_map` | 一篇文献的思维导图：大纲（Markdown 嵌套列表），节点后面方括号里是出处的页码和原句；没有导图时 `nodes` 为 0 |
| `get_paper` | 一篇文献的完整记录、词条和附件；`journalMetrics` 是它的期刊的影响因子与分区（查不到为 null） |
| `journal_metrics` | 查一种期刊的影响因子与分区（JCR 2025、中科院分区表升级版 2025、新锐期刊分区表 2026、国际期刊预警名单 2025）：`--journal` 给刊名（全称或缩写）或 ISSN，或 `--paper-id` 用一篇文献的期刊；数据随应用附带，不联网 |
| `list_figures` | 图片库：从 PDF 里截下来收藏的图片、自己上传的图片（`uploaded`）和模型生成的图片（`drawn`），各自的图号、图注、标签、备注、出处（文献和页码）、图片文件的路径，以及它在稿件里的地址（`address`：稿件里单独一行写 `![图注](address)` 就放进这张图）；可按 `--query`、`--tag`、`--paper` 筛选 |
| `list_methods` | 方法库：从文献里收藏的实验方法，各自的名称、原文（文献的原话）、备注、标签、出处（文献和页码）和关联的图片（图号和图注）；可按 `--query`、`--tag`、`--paper-id` 筛选 |
| `list_introductions` | 导言库：从文献的引言里收藏的段落（别人怎样开篇、引入问题），各自的名称（引入方式）、原文、备注、标签和出处；可按 `--query`、`--tag`、`--paper-id` 筛选 |
| `search_fulltext` | 在已保存的全文里找短语或关键词，返回页码和逐字片段。整个短语不分大小写，跨行和行末连字符断开的词也算。`--in all` 还查附件的正文、PDF 上的标注（标出的原文和写在标注上的话）、笔记、题目和摘要，每处多一个 `kind`（`fulltext`、`mark`、`notes`、`title`、`abstract`），标注的还有 `mark`（种类）和 `written`（是否在写上去的话里），附件的有 `file`（`S1`…）；题目、摘要和笔记没有 `page`。不给 `--in` 时和以前一样只查全文 |
| `read_relevant_pages` | 按一个问题或一组关键词，从文献库已保存的全文里挑出最相关的几页，把整页原文一次给出，每页带文献和页码（`--pages` 最多几页，默认 6，最大 12）。按词挑：词在一页里出现得越全越靠前，参考文献表里的出现不算。`matched` 是有这些词的页数。只找一句话在哪里用 `search_fulltext` |
| `read_fulltext` | 按页读取全文，一次最多 8 页。参考文献表默认略去，原处写着略去几条；要连同它一起读，加 `--references true` |
| `read_fulltext_section` | 用 `--section abstract` 读取文献记录中的摘要，页码为 0。按部分读全文时，`--section` 是 `introduction`、`methods`、`results`、`discussion`、`other`（综述的主题章节等）或 `legends`（图注和表注）。一段一段给出，每段带页码；页眉页脚、参考文献、致谢和作者信息不在其中。一次给出的段落有上限，没读完时结果里有 `next`，填进 `--from` 接着读。一篇全文认出了哪些部分、各在哪几页、多少字，见 `get_paper` 的 `sections`（这个工具的结果里也有）。分节是按版面和标题认出来的，认不出时按页读 |
| `read_table` | 读一个表格文件里的行：文献的表格附件（副表、补充表格，`--resourceId`，ID 见 `get_paper` 的 `files`）或本机文件（`--path`）；`.xlsx`（`--sheet` 按名称或序号选表）、`.csv`、`.tsv`。`--find FLC` 只取含这个词的行，`--columns '["Gene","padj"]'` 只取这几列（列名或字母），`--from` / `--rows` 翻页（默认 50 行，最多 500）。返回 `sheets`、`rowCount`、猜出的表头 `header`、`rows`，没读完时有 `next`。只读 |
| `find_citations` | 为一段文字逐句找出库里可能支持它的文献和它自己最贴近的一句原文（按词语找出的候选；文字和文献语言不同时用 `queries` 给各句配检索词） |
| `list_references` | 查一篇文献引用了多少篇、引用了哪些（`--paperId`）：`total` 是条数，`inLibrary` 是其中文献库里已有的。`--numbers` 只取这几个编号（正文里的 [12] 是哪一篇），`--query` 只取含这些词的（作者、期刊、年份），`--limit 0` 只给数量；都不给时按它自己的顺序列，`--from` 和 `--limit` 分批，一次默认 50 条、最多 200 条。先从已保存的全文里逐条切分（`source` 是 `pdf`，每条带原文、编号和所在页），没有全文或认不出时改用出版商登记在 Crossref 的那一份（`crossref`，会发送这篇文献的 DOI）。文献库里已有的带 `paperId`，`notRead` 是没能切分出来的编号 |
| `read_citations` | 从一篇文献的 PDF 里取出正文的每一处引用，用来逐条核查（`--paperId`）：`sentences` 是带引用的句子总数，`checkable` 是其中有被引文献的全文或摘要可以对照的。`citations` 按正文顺序分批给出原句、页码和它引用的每一篇（`has`：`fullText` / `abstract` / `record` / `notInLibrary` / `notRead`），有全文的带几句最贴近的原文（`candidates`，只是候选），只有摘要的在 `abstracts` 里给出摘要全文。`--from` 和 `--limit` 分批（默认 10 句，最多 20 句），`--numbers` 只取引用了这几条的句子；第一批带 `unchecked`，列出没有文字可以核对的。只读，不联网 |
| `read_manuscript_citations` | 同上，取的是写作页一份稿件里文献库的引用（`--manuscript`）；`unchecked` 的 `typed` 是手打的引用有几处 |
| `record_citation_checks` | 按编号和版本标识保存判断及证据，返回核查进度和下一批，详见[整篇引文核查](#整篇引文核查) |
| `check_published_abstract` | 按 DOI 从 Crossref 或 Europe PMC 查询发表版摘要并单独缓存，保留原文件 |
| `inspect_citation_page` | 查看被引文献或 PDF 附件的指定页，返回 JPEG 图片 |
| `import_cited_works` | 把一篇文献的参考文献表里的几条收进文献库，并查找开放获取的全文（`--paperId`、`--numbers`，一次最多 30 条）。按原文到 Crossref 查找，只采用题目相符的记录，已有的不重复添加；会把条目的文字发给 Crossref，把 DOI 发给 OpenAlex、Europe PMC 和出版商 |
| `list_citing` | 查一篇文献被引用了多少次、被哪些文献引用（`--paperId`）。依次问 OpenAlex、Europe PMC、Semantic Scholar，第一个答得上的给出结果：`source` 是哪一家，`notAnswered` 是前面没答上的原因；`--source openalex|europepmc|semanticscholar` 只问一家。`citedBy` 是被引次数，`citing` 逐篇给出题目、作者、期刊、年份、DOI / PMID 和它自己的被引次数，文献库里已有的带 `paperId`。`--order cited`（被引最多在前，默认）或 `newest`，只有 OpenAlex 能排序；`--page` / `--limit` 翻页（默认 20 篇、最多 200），翻页时带上 `--source`；`--limit 0` 只给次数。会把 DOI 或 PMID 发给这几家。只读 |
| `find_passages` | 在一篇文献里找出最贴近给定句子的原文：稿件里引用它的那句话依据的是哪一句（摘要和全文里的句子，全文里的带页码；语言不同时用 `queries` 给出检索词） |
| `find_sentences` | 写作参考：库里各篇文献在同一部分（摘要、导言、方法、结果、讨论）的句子；给 `--query` 时按相近程度排，不给时返回各篇这一部分的开头 |
| `search_online` | 在 PubMed、Europe PMC、Crossref 或 arXiv 试运行一个检索式，不写入；标出每条结果是否已在库中 |
| `web_search` | 用网页搜索引擎搜索互联网（DeepSeek、Jina 或 You.com，按桌面「设置 › AI › 任务 › 网页搜索」；`--engine` 指定一个），返回标题、网址、摘要、站点和发布时间；`--content` 附上网页正文，`--count` 默认 8。不需要文献库，不写入。DeepSeek 的 Key 与它的模型共用，Jina、You.com 的 Key 也可以放在环境变量 `JINA_API_KEY`、`YDC_API_KEY` |
| `find_metadata` | 为缺 DOI 或题目的文献按题目到 Crossref、Europe PMC 和 arXiv 查找可能对应的记录，不写入；返回各来源的情况和候选（相似度、一致与不一致之处、是否已是库里的另一篇）。`--paper-id` 必填，`--title`、`--author`、`--year` 可选。写入由人在窗口里核对后确认 |
| `check_search` | 拿一个检索式的命中结果和已经做出的收录判断对照，不写入：已纳入的文献检出多少（`included`）、排除的带进多少（`irrelevant`）、待判断的命中多少（`waiting`）、文献库里没有的有多少（`new`），每项是 `found` / `of`；`missed` 是它没检出的已纳入文献（最多 20 篇，`missedCount` 是总数）。`--source`、`--query` 必填。PubMed 按 PMID 对照全部命中；Europe PMC 只看最新的 1000 条，arXiv 600 条，Crossref 相关度最高的 200 条，这时 `whole` 为 `false`，数字是下限 |
| `screening_signals` | 从已经做出的收录判断里统计能把待判断文献分开的特征：作者（`authors`）、总在一起发表的合作者（`teams`）、题目和摘要里的主题词（`terms`）、期刊（`journals`），每条有它在已纳入、排除、待判断文献中各出现在几篇和偏向（`leans`：`include` / `exclude`）。不确定的文献不当作依据；已纳入或排除不足 3 篇时各项为空，`note` 说明原因 |
| `check_retractions` | 按 DOI 到 Crossref 核对文献有没有被撤稿、有没有关注声明或更正（其中有 Retraction Watch 的记录），只发送 DOI；结果记在文献库里，不改题录（会改动文献库）。`--paper-ids` 只核对这几篇，省略时核对整个文献库。返回核对了几篇（`checked`）、Crossref 里没有的（`unknown`）、没有 DOI 的（`noDoi`）、有更正的（`corrected`），以及已撤稿（`notice` 为 `retracted`）和有关注声明（`concern`）的每一篇和它的声明（`papers`，`new` 是这次才发现的）；中途断网时 `stopped` 写明原因，已经核对的留着。没有记录不等于没有问题：Crossref 收到的撤稿并不完整。此后 `list_papers` 里这两种文献带着 `notice` |
| `list_searches` / `save_search` / `remove_search` | 查看、保存、删除检索式（后两个会改动文献库） |
| `run_search` | 运行一个保存的检索式并导入，已有的文献跳过，返回批次号（会改动文献库）。新文献先放在「筛选」里等用户判断（结果里的 `inbox` 是篇数），判断之前不在文献列表里：`list_papers` 只在 `--screening pending`（或 `uncertain`：判为不确定、留到下一轮的）时列出它们（带 `inbox: true`），`library_status` 的 `inbox` 是这样的篇数。还没建成文献库的首页对话里，收进来的文献直接是对话的文献 |
| `list_imports` / `undo_import` | 导入记录；整批撤销一次导入：处理过的文献保留，没动过的移出文献库（不进回收站，以后的检索还能再导入），它们的记录另存为文献库文件夹里的 `removed/undone-import-<批次号>.bib`，路径在结果的 `setAside` 里（撤销会改动文献库） |
| `sync_searches` | 运行到期的检索式（所有开启了自动更新的文献库，或指定的一个），新文献同样先进入「筛选」。「自动更新」关着的文献库不会运行，用 `-l` 指定它也一样，结果里 `runs` 为空；`--force` 不看间隔，也不看这个开关，运行所有已启用的检索式（会改动文献库）。开启了自动更新的文献库还会到 Crossref 核对撤稿，每篇文献一个月一次，新发现的列在 `retractions` 里（没有就没有这一项） |
| `list_bulletins` / `read_bulletin` | 列出一个文献库的简报（可按 `--level daily`、`weekly`、`monthly`、`quarterly`、`yearly` 只看一级）；读一期，返回 Markdown 和其中的文献 id，不写 `--id` 时读最新的一期。只读。简报由窗口写成：只运行 `wisp sync_searches` 而不开窗口时，不会出新的简报 |
| `screening_queue` | 按筛选页的顺序列出等用户判断的文献（待判断的，和按当前目标重新判断后助手看法与用户不同的），每篇带记录、摘要和助手的建议；`group` 只列一部分（`included`、`uncertain`、`irrelevant`、`differs`、`stale`、`none`），`offset` / `limit` 分页，`skip` 先去掉一组文献 ID 再分页（回答里的 `skipped` 是去掉了几篇），`counts` 是各部分的篇数。只读：手机的筛选读的就是它 |
| `suggest_screening` | 为一篇文献提出收录建议（结论、理由、逐字引文、把握）；结论只有三种：`included`（确定该纳入）、`irrelevant`（确定不该纳入）、`uncertain`（现在定不了，留给用户下一轮）。不改变收录判断，由用户在筛选页确认 |
| `suggest_field` | 为一篇文献的一个自定义词条提出取值（附逐字引文）；不改动词条，由用户在提取页确认。单选词条只接受它的选项 |
| `organise_papers` | 整理已有的文献：`changes` 是一个 JSON 数组，每项给出文献 `id` 和要改的方面（`addTags`、`removeTags`、`starred`、`reading`、`note`）；全部写入或全部不写。标签按文献库已有的写法写入：开头的 `#` 不算名字，和已有标签只差大小写或全角半角的写成已有的那一个。不能改收录判断和自定义词条 |
| `list_cite_styles` | 列出导出 Word 时可用的引用样式（CSL）：常用的内置样式（先是顺序编码的，再是著者-出版年的，带界面上显示的短名 `short`）、自己添加的和 Zotero 里装的、全部内置样式 |
| `read_cite_style` | 读取一个引用样式的 CSL 定义（`--style csl:nature`）；只读 |
| `try_cite_style` | 用文献库里的文献试排一个样式（`--style` 已有样式，或 `--csl` 一份 CSL 定义），不保存：正文引用和参考文献条目各是什么样子 |
| `read_docx_citations` | 读一个在别处写好的 Word 文件引用了什么（`--path a.docx`），不改文件：正文里的引用、参考文献表的每一条和它是怎样识别的（Zotero 域、文献库里的文献、条目自己的文字…），以及重排时会保持原样的引用和原因；`--lookup` 联网查 Crossref |
| `import_docx_references` | 把一个 Word 文件参考文献表里的文献收进文献库（`--path a.docx`），不改文件：识别方式同 `read_docx_citations`；默认联网查 Crossref（`--lookup=false` 不查），没有 DOI 的条目按文字查、题目和年份相符才补上 DOI。按 DOI、PMID、题目去重，可以重复运行；没能识别的条目列在 `unresolved`，不收进来，`--entries` 给出它们的 CSL-JSON 后只收这几条 |
| `link_citations` | 把写作页一份稿件里手打的引用（`[12]`、`[2, 4–6]`、上标编号、`(Zhang et al., 2024)`）换成稿件的引用 `[@键]`（`--manuscript` 稿件的 ID 或题目，只有一份时可省略），一次换完全稿，不用模型。按稿件所出自的 Word 文件的参考文献表认编号；只换所引的每一条都确定是文献库里某篇文献的那些，一组里有一条拿不准就整组不动，引用以外的文字一字不改，参考文献表那一节不动。表里的文献还不在库里时先运行 `import_docx_references`。结果说换了几处、留下了哪些、为什么（`left`、`notInLibrary`、`doubtful`），以及参考文献表和正文引用对得上多少（`list`）；每节改动前的文字留作版本，再运行一次不会多改 |
| `restyle_docx` | 把 Word 文件的引用和参考文献表按一个 CSL 样式重排，写成新文件（`--path a.docx --style csl:nature`，或 `--csl` 一份 CSL 定义；`--output b.docx`，省略时写在原文件旁边、文件名加 `-restyled`；`--track` 把改动写成修订）。引用是能跳到条目的域；原文件不改，已有文件不覆盖 |
| `save_cite_style` | 把一份 CSL 定义存为自己的引用样式（`--name my-journal.csl --csl …`），写在数据文件夹的 `styles/` 下，之后可在 设置 › 写作 里设为默认，或在写作页「导出」里的「引用样式」给一份稿件选用 |
| `import_manuscript` | 把一个在别处写好的稿件文件导入写作页，成为一份新稿件（`--path a.docx`，也可以是 `.md`、`.tex`、`.txt`，或一个文件夹：里面有 LaTeX 主文件时导入它，否则里面或它的下一层只有一个 .docx / .md 时导入它，有几个时报错并列出），等同于写作页的「导入」：原文件不改，正文按标题分节（Word 文件没有用标题样式时按看起来像标题的段落分，结果的 `guessedHeadings` 列出它们），Word 里的批注一起带进来，正文里的图片收进图片库并在稿件里显示，表格（连同其中的图片）留在文件的副本里；Markdown 文件里单独成行的图片（`![图注](figures/fig1.png)`，地址相对于这个文件；PNG、JPEG、WebP）收进图片库并在稿件里显示，结果的 `figures` 给出新收进几张（`added`）、原来就有几张（`known`）和没带进来的（`left`，各带原因）。正文里的引用保持文件里的写法。同一个文件已经是稿件时不再导入一份（`already`） |
| `make_slides` | 把内容做成一份 PowerPoint 幻灯片，写成新文件（`wisp make_slides '<slides 的 JSON>' --paper-id P-… --output talk.pptx`）。`slides` 是一个 JSON 数组，每页给 `title`、`bullets`（字符串数组，以两个空格开头的是上一条下面的小点）、`figure`（图片库里一张图的 ID，图注和出处自动带上）或 `image`（本机 PNG / JPEG 的路径）、`caption`、`source`（页脚的出处）、`notes`（讲稿备注）；只有 `title` 的一页是分节页。`--title`、`--subtitle` 是标题页，省略时取 `--paper-id` 那篇文献的题目和作者、年份、期刊。版面由程序排：字号按内容选，要点放不下时接着排到下一页。`--reference lab.pptx` 让新文件建在一份已有幻灯片的母版和版式上（背景、配色、字体、标志都跟它一样，它自己的幻灯片不带过来）。已有文件不覆盖；`--output` 省略时写在「文档」文件夹，文件名是标题 |
| `make_web_slides` | 把内容做成网页幻灯片，写成新文件夹（`wisp make_web_slides '<slides 的 JSON>' --paper-id P-… --template lecture --output talk`）：一个在浏览器里放映的网页，`papers/` 里是引用到的 PDF 副本。每页的写法和 `make_slides` 一样，另有 `more`（拓展内容，Markdown，只在课后模式里显示）。要点末尾用 `[p.5 "原文里逐字的一句"]` 写依据，依据在另一篇文献里时写 `[P-… p.5 "…"]`；它不显示在幻灯片上，变成打开 PDF 那一页的链接，原句在副本里标成高亮。`--template` 是 `default`、`lecture`、`dark`、`journal`。结果里 `pointsLinked` 是能点到原文的要点数，`quotesNotFound` 列出在 PDF 里没有逐字找到的句子。已有文件夹不覆盖 |
| `read_slides` | 读一个 PowerPoint 文件（`--path lab.pptx`）作为做幻灯片的参考，不改文件：每页的标题、要点（下一级以两个空格开头）、备注和图片数，用到的版式，主题的字体和颜色，以及用它作 `--reference` 时新幻灯片会用的三个版式（`asReference`）。页多时用 `--from`、`--count` 分段读 |
| `picture_to_svg` | 把一张位图（PNG、JPEG、WebP）照原样重画成可以编辑的 SVG，写成新文件（`wisp picture_to_svg --image fig1.png --output fig1.svg`，`--image` 也可以是图片库里一张图的 ID）。由设置里「助手」用的模型来画，它要能看图：画一版、渲染出来和原图对比、再改，直到看不出差别或用完轮数（`--rounds`，默认 6，最多 12）；要几分钟，进度写在标准错误上。`--wish` 写特别的要求，例如「字体用 Arial」。省略 `--output` 时写在原图旁边，图片库的图写在「文档」文件夹；已有文件不会覆盖。结果有 `path`、`likeness`（和原图的相似度，满分 100）、`rounds`（每一轮的相似度，`kept` 是有没有采用）、`ended`（`done` 模型认为画好了、`settled` 连着三轮没有更像、`rounds` 轮数用完、`failed` 后面一轮没成功而保留了之前的）和 `model`。图是照着重画的，不是原始数据，用之前对照原图核对文字、数字和数据点；照片画不成，会报错说明 |
| `search_text_file` | 在本地文本文件（例如对话中粘贴超长内容生成的 `pasted/...txt`，或 `.txt`、`.md`、`.log` 等纯文本文件）中按关键词或正则表达式检索（类似 grep：`--path`、`--query`、`--regex`、`--case-sensitive`、`--context`、`--limit`、`--from`），返回命中行号和合并后的上下文片段；只读 |
| `read_text_file` | 按行分段读取本地文本文件（`--path`、`--from`、`--lines`），单行超长时支持 `--char-offset`、`--max-chars` 按字符切片；只读。Wisp Study 自己的设置文件（`settings.json`、`oauth.json` 等）不读，`search_text_file` 也一样 |
| `list_manuscripts` | 列出写作页的稿件：题目、语言、各节的名称和长度。每节和全稿的 `words` 和写作页大纲的数法一样（中文按字，英文按词，一处 `[@Key]` 算一个）；`characters` 是字符数 |
| `read_manuscript` | 读取一份稿件的正文，可以只读一节；每节的 `words` 是这一节的长度，`paragraphWords` 是它各段的长度，最外层的 `words` 是全稿的，数法同上；`--from-paragraph` 和 `--section` 一起用，从这一节的第几段读起；从 Word 导入的稿件，每节附着原文件在这一节里还有什么（`inWord`），加 `--word` 返回这一节在原文件里的 XML；只读 |
| `share_folder` | 让文献库和一个共享文件夹保持同步，`--folder` 必填：空文件夹新建共享（`--name` 是它的名字），已有的共享则加入；随后同步一次（会改动文献库，并写入那个文件夹） |
| `sync_shared_folder` | 和共享文件夹同步一次：发出这里的新改动，收进别人的；返回发出、收到、等待中（别的文件还没同步到）的记录数和修改建议数。这两个工具不给窗口里的助手 |
| `export_manuscript_package` | 把一份稿件导出为稿件往返包（`.wispms`），`--path` 必填，已有文件不覆盖；`--pdfs true` 带上所引文献的 PDF；`--manuscript` 只有一份稿件时可省略 |
| `take_manuscript_package` | 收回稿件往返包，`--path` 必填：没有这份稿件就照原样建成，已有就把对方新做的改动变成署名的修改建议（不改用户的文字），返回新记录、建议（`both` 是两边都改过的段落）和直接并入的数目（会改动文献库）。这两个工具不给窗口里的助手：往外发稿件由人自己做 |
| `manuscript_contributions` | 一份稿件的署名：每位成员（和应其请求写作的助手）在现稿里最后写成的文字、起草和改过别人的段数、批注数，以及作者贡献声明（CRediT）和 AI 使用声明；`--manuscript` 只有一份稿件时可省略；只读。命令行写下的改动记为设置里的署名人，`wisp mcp` 里 AI 客户端写下的记为这个客户端（`MCP · 客户端名`）应署名人之请写的 |
| `edit_section` | 逐处修改稿件的一节：`--edits` 是一个 JSON 数组，每项是 `old`（从这一节逐字摘出的原文，留空表示加在末尾）和 `new`（改成的文字，留空表示删去）；没有提到的文字不动。引用写作 `[@Key]` 或 `[@文献ID]`。改动前的文字留作这一节的一个历史版本（会改动稿件） |
| `write_section` | 写出稿件一节的全文：`--text` 是这一节完整的新正文，现有的文字整节换成它，用于空的一节或整节重写（只改几处用 `edit_section`）。不会把写了内容的一节清空；这一节原来有文字时，结果里的 `replaced` 是替换前后的字数。改动前的文字留作这一节的一个历史版本（会改动稿件） |
| `read_translation` | 读取稿件的译稿：主稿和译稿逐段对照，可以只读一节（`--section`）；`--language` 是译稿的语言，稿件只有一种译稿时可以省略。每段有编号（`paragraph`）、原文（`source`）、译文（`translation`）和状态（`state`：未译、模型译的、改过的、原文已改），还有这些段落用到的术语表条目和稿件的翻译要求；只读。稿件要先在写作页打开过译稿 |
| `edit_translation` | 逐处修改译稿里一节的译文，主稿不动：`--edits` 是一个 JSON 数组，每项是 `old`（从这一节某一段的译文里逐字摘出）和 `new`（改成的文字，留空表示删去）；一项只改一段里的一处，没有提到的译文不动。改过的段落算用户改过的，翻译模型不再覆盖；原来是用户亲手改的译文，会先搁置一份。返回改了几段，以及改后和原文对不上的引用、术语和数字 |
| `write_translation` | 写出译稿里一段的完整译文：`--section`、`--paragraph`（`read_translation` 里的编号，0 是这一节的名称）、`--text`。用于还没译的一段或整段重译；只改几处用 `edit_translation` |
| `set_outline` | 设定一份稿件的大纲：`--sections` 是一个 JSON 数组，按顺序列出各节（保留的节带 `id`，可以改名、改类型、换位置；不带的是新加的），可同时给 `--title`、`--language`。没列出的节，没写过内容的去掉，写过的保留在最后（会改动稿件） |
| `find_pdf` | 为没有 PDF 的文献查找开放获取的全文（arXiv、OpenAlex 和 Europe PMC 列出的开放获取文件、部分出版商的开放获取文章），下载后附到原条目并读出文字；取回的文件是论文的补充材料（开头几页只有附图、附表）时不保存，接着试下一个地址；`--paper-id` 只处理一篇，`--limit` 一次最多几篇，`--look-only` 只列出候选地址不下载。不绕过付费墙或登录；会把 DOI 或 PMID 发给这些服务（会改动文献库） |
| `compress_pdf` | 压缩文献库里过大的 PDF：长边超过 2400 像素的图片缩到 2400 像素，照片存为 JPEG，线条图保持无损，文字、页面和标注不变，并核对每页文字与原来一致；至少小一成才替换，附件 ID 不变。`--resource-id` 只压缩一个附件，`--paper-id` 压缩一篇文献的所有 PDF。结果里 `outcome` 是 `compressed`、`not_worth` 或 `failed`，`original` 是移到 `removed/` 的原文件。带密码或权限保护的 PDF 不处理（会改动文献库） |
| `ocr_pdf` | 文字识别（OCR）：为读不出文字的 PDF（扫描件、字体没有文字编码的文件，`list_papers --fulltext textless`）读出页面上的文字，按页保存，之后 `read_fulltext`、`search_fulltext`、`find_sentences` 都用得上。引擎按桌面「设置 › AI › 任务 › 文字识别」（`--engine` 指定一个）：DeepSeek OCR 把整个文件上传到 DeepSeek，每个文件最多 1000 页、100 MB，按页计费，Key 取「设置」里的或环境变量 `DEEPSEEK_API_KEY`；系统文字识别（`system`，macOS 和 Windows 自带）在本机读，不上传、不计费，没有 DeepSeek 的 Key 时用的就是它，桌面「设置」里下载过版面模型时也按它摆正页面、排阅读顺序；看图模型（`model`）只能在桌面应用里用。`--resource-id` 只读一个附件，`--paper-id` 读一篇文献的 PDF，都不给时处理文献库里所有读不出文字的 PDF，一次最多 `--limit` 个（默认 10，最多 50），`remaining` 是还剩几个。每个文件的 `outcome` 是 `read`（`pages`、`pagesWithText`，`cutPages` 是内容太多没读完的页）、`no_text`、`failed`（`error` 是原因），按名指定时还有 `has_text` 和 `unreadable`（设了密码等）；连续 3 个失败就停下。已有文字的文件不动；例外是按名指定的文件识别过、却有页面没读出文字时，只把这些页再送去读一次（只上传、只计这几页），读出的放回原处，结果多 `retriedPages`（送去几页）和 `filledPages`（读出几页）。 |
| `import_url` | 按网址添加一篇文献（`--url https://…`）：文献在出版商网站上的页面，或 PDF 本身的地址。网址只用本机的网络请求一次（校园网能下载的就能取到）；网页上的 `citation_doi`、`citation_pmid` 等标签给出编号，按编号查询信息后添加（已有的不重复），再下载网页标出的 PDF（`citation_pdf_url`），拿不到时找开放获取的版本（同 `find_pdf`）。网页打不开但网址里写着 DOI 时按这个 DOI 添加；PDF 地址按拖入的 PDF 处理。结果里 `outcome` 是 `added`、`attached`、`held`、`in_trash`、`not_recognised` 或 `failed`，`pdf` 是 `saved`、`had` 或 `none`（`pdfReason` 说明原因）。一个网址最多花两分钟（查询信息和找开放获取的版本都算在内），到时已经添加的文献保留，原因里会说「花的时间太长」；缺的 PDF 可以再用 `find_pdf` 找。不登录、不带 cookie、不冒充浏览器，除 PDF 地址外不跟随网页上的链接（会改动文献库） |

全文检索第一次用到某个 PDF 时会提取它的文字并缓存到库里，同时按标题把它分成导言、方法、结果、讨论并切成句子，之后即时返回。

代理用的是应用「设置 › 网络」里的同一个设置；`find_pdf` 这类找全文的请求用其中「查找全文的代理」那一项（`settings.json` 里的 `"fulltextProxy"`：`direct` 不走代理，是默认；空字符串和别的请求一样；或一个地址）。「文献数据库」里的联系邮箱和 NCBI API Key 也一样：`wisp` 的检索和元数据查询带着它们去问 PubMed、Crossref 和 Europe PMC；没有窗口的机器上可以把 Key 放在环境变量 `NCBI_API_KEY`，或者在 `settings.json` 里写 `"contactEmail"` 和 `"ncbiApiKey"`。

## 整篇引文核查

用 `read_manuscript_citations --manuscript M-ID --resume` 读取稿件，核查论文用 `read_citations --paper-id P-ID --resume`。返回的 `revision` 标识本次编号和来源，`citations` 列出待核对的引用句。先按 `focus` 确认每篇承担的论断，再查 `candidates`、原页 `matches` 和 `supplements`。`possibleSecondary` 提醒核对转引，`versionWarning` 提醒核对版本。可按需用 `check_published_abstract` 联网查同一 DOI 的摘要，用 `inspect_citation_page` 取得指定页的 JPEG，或用 `read_table` 核对副表。

```sh
wisp read_manuscript_citations -l L-ID --manuscript M-ID --resume
wisp record_citation_checks -l L-ID --manuscript M-ID --revision REV \
  --results '[{"n":1,"verdict":"supported","evidence":[{"source":1,"page":8,"quote":"exact quotation"}]}]'
wisp read_manuscript_citations -l L-ID --manuscript M-ID --from 1 --limit 1 --details
```

示例中的 ID、REV、编号、页码和摘录都换成实际值。每次保存 1 到 20 处，`source` 从本句的 1 起算，摘要用第 0 页，发表版摘要加 `published: true`。附件填 `resourceId`，副表以 `sheet` 指明表页、`page` 指明行号，均从 1 起算。整批通过后返回下一批和 `progress`。`review` 表示需要二次核对，核对后填写 `reviewed: true` 和 `reason`。`checked` 等于六种最终结论的合计，另列 `remaining`、`pendingReview` 和 `unavailable`。`incompleteSources` 标出已给结论但缺少部分来源证据的编号。想调出已存结果，用 `--details` 和 `--from`，省略 `--resume`。

默认任一条未通过校验都不会写入本批。桌面整篇核查自动启用 `deferInvalid`，命令行可用 `--defer-invalid` 开启。开启后，摘录或来源覆盖未通过校验的编号列入 `deferred`，只保留能核实的摘录。先处理工具返回的下一批，再处理带 `review` 的编号。重复初审不会覆盖已保存的结果。显式复核后仍未通过校验的编号列在 `progress.needsAttention`，不计入 `checked` 或六类结论。这时 `finishedReadable` 可以为真，`complete` 仍为假。单独更正时用默认严格模式提交该编号、最新版本及核实后的证据。稿件版本失效、编号重复或越界仍会退回整批。

## 小组的服务器

| 命令 | 用途 |
|---|---|
| `wisp serve` | 把一个文献库作为小组的服务器：`--library` 指定文献库（只有一个时可省略），`--bind` 监听的地址，默认 `127.0.0.1:4877`，给组里其他电脑用时写 `0.0.0.0:4877`。每个请求在标准错误里记一行（方法、路径、状态），不记令牌。Ctrl+C 停止 |
| `wisp serve-token` | 发令牌：`--name` 给谁，`--role` 是 `owner`、`writer`（默认）或 `reader`；令牌只打印这一次。`--revoke 名字` 收回 |
| `wisp connect` | 把这里的一个文献库连到服务器：`--url`、`--token`（或环境变量 `WISP_SERVER_TOKEN`），`--library` 可省略；令牌存进 `settings.json` |
| `wisp sync-server` | 和服务器同步一次，返回发出、收到、等待的记录数和正在写的人；`theirs` 是收到的里面不是你的改动（别人的，以及文献库开始记录之前就有的内容；你自己的字被别人采纳后回来的不算），`role` 是你在服务器上的角色，只读时 `kept` 是留在本机没发出的改动数，`note` 说明它们不会发给小组 |

服务器先读请求头、凭令牌认人，再决定读不读请求体：没有令牌或令牌不对的请求，请求体一个字节也不读；只读成员只能发很小的请求（说自己在写哪一节），能写的成员一次推送、一个文件各最多 512 MB。还没认出令牌的连接最多 64 个，满了就让最早的那个让位；认出令牌的请求最多同时答 32 个，多出来的会收到「服务器正忙」，没有令牌的连接再多也挤不掉成员。请求头要在 5 秒内到齐，每次读写最多等 30 秒，太慢的请求不再等。「谁在写哪一节」以各人的令牌为准：一个令牌只能说自己的位置，显示的名字和颜色是服务器记着的那位成员的，从没写过东西的令牌（只读成员）显示发令牌时 `--name` 给的名字。经反向代理（如 nginx）对外时，这些只管到代理为止：nginx 默认先收下整个请求体再转交（没有令牌的请求体也照收），默认请求体上限只有 1 MB（推送和上传文件会被它先拒掉），所以要设 `client_max_body_size 512m`，最好再设 `proxy_request_buffering off`，让它边收边转交、不先攒下整个请求体；「不读没有令牌的请求体」只对直接连到 `wisp serve` 的请求成立。

## 手机的中转服务器

| 命令 | 用途 |
|---|---|
| `wisp relay` | 手机和电脑之间的中转服务器：`--bind` 监听的地址，默认 `127.0.0.1:4879`；`--key` 设一个密钥（更好的办法是放在环境变量 `WISP_RELAY_KEY` 里，这样它不会出现在进程列表里）。每个请求在标准错误里记一行（时间、方法、路径、状态），路径里的房间号只留前 6 位，不记令牌、密钥和内容。Ctrl+C 停止 |

在外面的手机连不到家里或学校网络里的电脑，两边都只能往外发请求，所以中间要有一个双方都连得到的服务器。它只转交加了密的内容：钥匙只在配对的手机和电脑上，中转服务器读不出转交的是什么。它不读数据文件夹，不读 `settings.json`，什么都不写到磁盘上：还没被取走的内容只放在内存里，最多留 24 小时，一个房间 30 天没人来就丢掉；重启之后手机和电脑会自己重新开房间接着用。一台电脑配对一部手机用一个房间，每个房间、每个地址、整个服务器都有上限（一帧 512 KB，一边排队最多 32 MB，一个房间一天 2 GB，一个地址一小时开 10 个房间），超过了会告诉对方多久之后再试。

设了密钥，就只有知道它的电脑能在这个中转服务器上开新房间，别人拿到地址也用不了它。密钥只填在电脑上（设置 › 手机 › 中转服务器下面的「密钥」），手机不需要也不会知道它：配对链接里没有密钥，手机进的是电脑开好的房间。中转服务器重启后，电脑会带着密钥重新开房间，手机等它开好再接着用。没设密钥时，任何人都能在上面开房间（仍然读不到内容）。

电脑在这个中转服务器上用一条一直连着的 WebSocket 等手机发来的内容（中转服务器 `GET /` 答的里面有 `"socket":true`），每 25 秒发一个 `ping`；手机用「长轮询」，一个请求最多挂 25 秒。代理是 HTTP 或 SOCKS5（含 SOCKS5h）时，WebSocket 也经过代理；HTTPS 代理和 SOCKS4 转不了 WebSocket，WebSocket 连不上时电脑就照旧长轮询，一小时后再试 WebSocket。这些都是自动的，设置里不用选。

对外要用 HTTPS，放在 nginx 或 Caddy 后面。nginx 要注意：要把 WebSocket 的升级转过去（下面的 `proxy_http_version`、`Upgrade`、`Connection` 三行；没有这三行，电脑会退回长轮询）；等待的请求最多挂 25 秒，WebSocket 每 25 秒有一个 `ping`，`proxy_read_timeout` 要大于 25 秒（默认 60 秒就够）；一帧最大 512 KB，默认的 `client_max_body_size 1m` 够用；按地址计的上限要靠 `proxy_set_header X-Real-IP $remote_addr` 认出真正的来源（只有代理和 `wisp relay` 在同一台机器上、从本机连过来时才认这个头）；最好再设 `proxy_buffering off`，让等到的内容马上转给对方。例如：

```nginx
location / {
    proxy_pass http://127.0.0.1:4879;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection $http_connection;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_read_timeout 60s;
    proxy_buffering off;
}
```

### 用 Docker 运行（前面是 Caddy）

仓库里的 `deploy/relay/` 用 Docker 在自己的服务器上跑 `wisp relay`，前面是 Caddy，它自己向 Let's Encrypt 申请和续期 HTTPS 证书（英文说明在 `deploy/relay/README.md`）。要有：一台一直开着、从外网连得到的服务器，装好 Docker 和它的 `compose` 插件；一个域名（或者域名下的一个名字），它的 DNS `A` 记录（用 IPv6 的话还有 `AAAA`）指向这台服务器；服务器的 80 和 443 端口对外开着。

1. `git clone https://github.com/xuzhougeng/WispStudy.git`，然后 `cd WispStudy/deploy/relay`。
2. `cp .env.example .env`，把 `.env` 里的 `DOMAIN` 改成你的名字，比如 `DOMAIN=relay.example.com`。
3. `docker compose up -d --build`：第一次会从仓库编译 `wisp`（只编译不带窗口的部分），要几分钟。
4. `curl https://relay.example.com/` 答 `{"relay":"wisp-study","version":1,"socket":true}` 就好了（设了密钥还有 `"key":true`）。Caddy 自己会把 WebSocket 转过去。把 `https://relay.example.com` 填进「设置 › 手机 › 中转服务器」，再「配对新手机」。

要设密钥的话，在 `.env` 里写 `WISP_RELAY_KEY=…`，再 `docker compose up -d`：`wisp relay` 从环境变量读它，不出现在命令行里。更新：`git pull` 后再 `docker compose up -d --build`。停掉：`docker compose down`。中转服务器什么都不写到磁盘上，重启后两边自己重新开房间。中转服务器和 Caddy 共用一个网络（`network_mode: "service:caddy"`），只在里面的本机地址上监听：外面只能经过 Caddy 连到它，Caddy 的请求从本机来，`wisp relay` 才认它带的 `X-Real-IP`，按地址计的上限才算得对。`.env` 里写 `DOMAIN=http://localhost` 可以在一台电脑上用普通 HTTP 试（手机只在局域网地址上接受 `http`）。这套文件还没在装了 Docker 的机器上跑过，证书那一步要有真的域名才能试。

### 放在 Cloudflare 上的中转服务器

不想自己管一台服务器的话，可以把同一个中转服务器部署成你自己 Cloudflare 账号里的一个 Worker（仓库里的 `relay-worker/` 文件夹，英文说明在 `relay-worker/README.md`）。不用开着任何机器；一个人用，Cloudflare 的免费套餐就够。电脑上的 Wisp Study 和手机上的应用都不用改，把它的地址填进「设置 › 手机 › 中转服务器」就行。

准备：一个 Cloudflare 账号（免费）；在中国大陆用的话，还要一个自己的域名，并把它的 DNS 交给 Cloudflare（见下面「用自己的域名」）。Cloudflare 给每个 Worker 的 `workers.dev` 地址在大陆经常连不上，只适合先试一试。

**部署（用命令行）**：要装 Node.js 22.12 或更新的版本（nodejs.org 上的 LTS 安装包）。

1. 取得这个文件夹：`git clone https://github.com/xuzhougeng/WispStudy.git`，或者在 GitHub 上 Code › Download ZIP 下载后解开。然后在终端里 `cd WispStudy/relay-worker`。
2. `npm install`：把 Cloudflare 的工具 wrangler 装进这个文件夹（不装到全局）。在大陆如果很慢或失败，用 `npm install --registry https://registry.npmmirror.com`。
3. `npx wrangler login`：会打开浏览器，登录 Cloudflare 并允许 wrangler 访问你的账号。
4. `npx wrangler deploy`：第一次部署时可能会让你给账号起一个 `workers.dev` 子域名，随便起一个没人用的就行。最后会打出地址：`https://wisp-study-relay.<你的子域名>.workers.dev`。想换名字，部署前改 `wrangler.jsonc` 里的 `"name"`。

也可以用 `relay-worker/README.md` 里的「Deploy to Cloudflare」按钮：它会把这个文件夹复制到你的 GitHub（或 GitLab）账号里的一个新仓库，再从那里部署，所以还要有 GitHub 或 GitLab 账号。

**用自己的域名**：域名要先加到 Cloudflare（免费套餐即可），在域名注册商那里把 DNS 服务器改成 Cloudflare 给的两个，等控制台显示已生效。再选一个还没有 DNS 记录的名字，比如 `relay.example.com`，在 `wrangler.jsonc` 里加上 `"routes": [{ "pattern": "relay.example.com", "custom_domain": true }],` 后再 `npx wrangler deploy` 一次；或者在控制台 Workers & Pages › wisp-study-relay › Settings › Domains & Routes › Add › Custom Domain 里加。DNS 记录和证书由 Cloudflare 自己弄好。之后可以在 `wrangler.jsonc` 里写 `"workers_dev": false` 再部署一次，关掉 `workers.dev` 地址。某个网络里连不连得上 Cloudflare 的地址，这里保证不了：先用手机的移动数据试一试。

**检查**：用浏览器打开这个地址，或者 `curl https://relay.example.com/`，答 `{"relay":"wisp-study","version":1,"socket":true}` 就是 Wisp Study 的中转服务器（设了密钥还会有 `"key":true`）。然后在「设置 › 手机 › 中转服务器」里填这个地址（后面什么都不加），输入框下面会说它有没有回答；再「配对新手机」，配对码里带着这个地址。以前经别的中转服务器配对的手机要重新配对才会改用它。

**密钥（可选）**：不设密钥时，谁来都能在这个中转服务器上开房间（一个地址一小时最多十个，仍然读不到内容）。设了密钥，就只有带着它的电脑能开新房间，手机只用电脑开好的房间，规则和 `wisp relay --key` 一样。在这个文件夹里运行 `npx wrangler secret put RELAY_KEY`，按提示输入密钥（一串够长的随机字符，比如 `openssl rand -base64 32` 打出来的），它作为加密的 secret 存在 Worker 上，不写进任何文件；`npx wrangler secret delete RELAY_KEY` 去掉。同一个密钥填进电脑上「设置 › 手机 › 在外面也能连」的「密钥」里，按「使用」；手机不需要。

**删掉**：在这个文件夹里 `npx wrangler delete`，或者在控制台的 Worker 页面 Settings › Delete；加过域名的话，再看一眼 Domains & Routes 和 DNS 记录。然后清空「中转服务器」，经它配对的手机要重新配对。

**花费**：Cloudflare 免费套餐每天有 10 万次 Worker 请求；Durable Object 每天 10 万次请求、13,000 GB-s 的运行时长，它的 SQLite 存储每天读 500 万行、写 10 万行、共存 5 GB；00:00 UTC 重新计算（[Workers 价格](https://developers.cloudflare.com/workers/platform/pricing/)、[Durable Objects 价格](https://developers.cloudflare.com/durable-objects/platform/pricing/)）。运行时长按醒着的时间算（128 MB × 秒），所以要看一直在等的那一边（电脑）怎么等：

- 用 WebSocket 等（`docs/dev/mobile.md` 里的 A socket for the side that waits）：没有东西经过时，Durable Object 10 秒后就睡了，睡着不算运行时长；电脑每 30 秒发的 `ping` 由 Cloudflare 直接回答，不叫醒它；有一帧来了才醒，把它推给电脑。手机不开时一天几乎不花什么。
- 用长轮询等：每个等待请求都让它醒着，电脑一直等，一天就是 86,400 秒 × 128 MB ≈ 11,059 GB-s，在免费的 13,000 以内。桌面版用 WebSocket 等；只有 WebSocket 过不去时（比如代理是 HTTPS 代理）才这样等，一小时后再试 WebSocket。所有房间放在同一个 Durable Object 里，这部分不随配对数增加。

手机总是用长轮询，只在应用开着的时候等：开一小时大约 460 GB-s，加上每小时 144 次等待请求，iPhone 在显示电脑在不在的页面上每 15 秒再问一次。请求次数：电脑长轮询时每个配对一天最多 3,456 次，用 WebSocket 时只有几次；问问题、看 PDF 再加一些。十万次够二十来个长轮询的配对。存储：每一帧大约写三行（存下、更新房间的计数、取走后删掉），一天远不到十万行。超过免费额度时，Cloudflare 到 00:00 UTC 之前都会拒绝请求，手机会说连不上电脑。付费套餐每月 5 美元。

**Cloudflare 看得到什么**：HTTPS 在 Cloudflare 那里解开，所以它看得到每个请求：路径里的房间号、令牌、每一帧的大小和时间、电脑和手机的 IP 地址。它读不出转交的内容：每一帧都用只有配对的电脑和手机才有的钥匙加了密，钥匙从不发出去；令牌也是从配对的秘密算出来的，但打不开帧。拿到令牌的人能往房间里放、取、删东西，所以 Cloudflare 能让传送中断或变慢（两边看到的就是中转服务器连不上），却伪造不了、也读不出一帧。这个 Worker 关掉了 Cloudflare 的 Workers Logs，你的账号里不留请求记录；`npx wrangler tail` 能实时看到它每个请求记的一行（方法、只留前 6 位房间号的路径、状态），不记令牌，不记内容。

**和 `wisp relay` 不一样的地方**：房间和还没取走的内容存在这个 Durable Object 自己的 SQLite 存储里（Cloudflare 的磁盘上，加着密，最多留一天），所以它睡着、被清出内存、重新部署之后都还在；`wisp relay` 只放在内存里，重启就没了。等待的一边可以用 WebSocket（见上面的花费），也可以照旧长轮询。两个都能设密钥，规则一样。所有房间暂存的内容合起来最多 512 MB（`wisp relay` 是 2 GB）。

## MCP

把 `wisp mcp` 配置给 AI 客户端，它就能通过 MCP（标准输入输出）使用同一组工具；`wisp mcp --read-only` 不提供会改动文献库的工具。提建议的两个工具 `suggest_screening` 和 `suggest_field` 也在其中：建议虽然不改变收录判断和词条，却要写进文献库，只读时同样不提供。配置如下：

```json
{
  "mcpServers": {
    "wisp-study": { "command": "/path/to/wisp", "args": ["mcp"] }
  }
}
```

### 一键接入 AI 客户端

不想手改配置的话，在「设置 › 通用 › 接入 AI 客户端」里，本机装了的 Claude Code、Claude、Codex、WorkBuddy 各有一行，点「接入」就把 `wisp mcp` 写进那个客户端自己的 MCP 设置，点「断开」再拿掉；它设置里别的内容都不动。客户端自己启动 `wisp`，不用开着 Wisp Study 的窗口，也不用令牌。

- Claude Code 通过它自己的 `claude mcp` 命令加上（用户级，所有项目都能用）；Claude 写进 `claude_desktop_config.json`，要退出 Claude 再打开才生效；Codex 写进 `~/.codex/config.toml`（设了 `CODEX_HOME` 就写那里），注释和顺序都保留；WorkBuddy 写进 `~/.workbuddy/mcp.json`。
- WorkBuddy 不会直接运行别的程序替它加的服务：接入后到它的「专家·技能·连接器 › 连接器 › 自定义连接器」里找到 wisp-study，点「信任」并打开开关。这一步是 WorkBuddy 的安全确认，只能你自己点。
- 客户端里已经有一个叫 wisp-study、指向别处的设置时，这一行会说出来，接入会把它换成这里的。

### 看页面和图

`view_page` 把一篇文献 PDF 的一页画成图片（`paperId`、`page`，从 1 数；有几个 PDF 时用 `resourceId` 指定），`view_figure` 给出图片库里的一张图（`figure`）连同图号、图注和出处；两者返回的就是图片，客户端的模型能直接看图、表、公式和版面。它们只给外面的客户端，窗口里的助手不用。

支持 MCP Apps 的客户端（比如 WorkBuddy）会把结果放进 Wisp Study 的阅读面板，不用开 Wisp Study 的窗口：

- 页面在 WorkBuddy 的侧栏里打开。面板里可以翻页（‹ ›、← →）和缩放，翻页时由面板直接去取那一页，不经过模型，也不花对话的轮次。
- 图片库的图留在回答里，几张图可以一起看；图出自的文献有 PDF 时，「第 N 页」打开它所在的那一页。
- 「引用」（引号图标）把面板里正在看的页或图连同图片放进提问框，再问「这页的图 2 讲了什么」，模型知道你说的是哪一页。不点就不会放：翻到哪页不会自己告诉模型。
- 右上角的箭头在 Wisp Study 里打开同一处。

不支持 MCP Apps 的客户端（Codex、Claude Code）照常收到图片。

### 回到窗口的链接

`wisp mcp` 请客户端的模型在回答里引用文献库的文献时，把出处写成链接：

```
wisp-study://open?library=文献库ID&paper=文献ID&page=5
wisp-study://open?library=文献库ID&figure=图ID
```

点一下，Wisp Study 就打开那个文献库，翻到那篇文献的那一页，或打开图片库里的那张图；应用没开时会先启动。`library` 写 ID 或文献库的名字都行。文献已经移走或进了回收站时，窗口里会说一声，别的什么也不做。链接由安装包登记（macOS 的 .app、Windows 的安装程序）；便携版不登记，点了不会打开。

### 由窗口启动的 MCP 服务

`wisp mcp` 由客户端自己拉起，不需要开着窗口。也可以让 Wisp Study 来提供：在「设置 › 通用 › MCP 服务」点「启动」，再点「复制配置」，粘贴到客户端的 MCP 配置里；打开「随 Wisp Study 启动」，以后打开应用时自动启动。客户端只需要一个地址和一个令牌，不用填 `wisp` 的路径：

```json
{
  "mcpServers": {
    "wisp-study": {
      "type": "http",
      "url": "http://127.0.0.1:4878/mcp",
      "headers": { "Authorization": "Bearer 复制配置里的令牌" }
    }
  }
}
```

Claude Code 也可以用一条命令加上：

```sh
claude mcp add --transport http wisp-study http://127.0.0.1:4878/mcp --header "Authorization: Bearer 复制配置里的令牌"
```

- 工具和 `wisp mcp` 相同，包括会改动文献库的；要只读的，用 `wisp mcp --read-only`。写入同样记在客户端的名下（「MCP · 客户端名」），你在窗口里写的仍是你的。
- 只在本机的 127.0.0.1 上监听，别的电脑连不上；没有令牌的请求和网页发来的请求都不回答。令牌第一次启动时生成，和 API Key 一样明文存在 `settings.json`（`mcpToken`），以后不变；想换一个，退出应用，删掉这一项再启动，然后重新复制配置。
- 默认端口 4878，被占用时在同一处换一个，停止后再启动生效，客户端里的配置也要跟着换。
- 应用退出，服务就停止；关闭窗口后留在后台时照常提供。停止时正在执行的调用会执行完。
- 传输方式是 Streamable HTTP：一次请求一个 JSON 应答，没有事件流（GET 返回 405），不收分块传送的请求体。

### 接着窗口里的讨论

在 Wisp Study 里和助手谈到一半，想换到另一个程序里接着做（跑一段分析、看配套代码），把 `wisp mcp`（或者窗口启动的 MCP 服务）配置给那个程序，然后直接对它说「接着 Study 里刚才那段讨论」就行，不用在 Wisp Study 里导出什么。它自己取：

1. `list_libraries`：`openLibrary`、`openPaper`、`openConversation` 是窗口正开着的文献库、文献和对话。
2. `read_conversation`：用这两个 ID 读那次对话。`openConversation` 为 null（已经从对话切到了 PDF 或别的页面），或者要的不是正开着的那次时，先用 `list_note_sources` 列出一篇文献（`--paper-id` 填 `openPaper`）或文献库的对话和问题，最近的在最前。
3. 按对话里的出处（文献 ID、页码、原句）用 `get_paper`、`read_fulltext`、`list_figures` 去读原文。

```sh
wisp list_libraries
wisp read_conversation -l L-实际ID C-实际ID
wisp read_conversation -l L-实际ID C-实际ID --questions '[1,2]'
```

`messages` 按说的先后给出问题（`user`）、回答（`assistant`）和助手当时的工具调用（`tool`，只是一行记录，不会重新执行），`question` 是第几个问题，和 `list_note_sources` 的序号相同。回答里的出处逐条列在 `citations`：`paperId`、`page`（没写页码时没有这一项）、原句 `quote`、附件 `file`（`S1`）和它的 `resourceId`；`sources` 是标签（`P3`）对应的文献。对话太长时给出最近的几个问题，其余的序号列在 `omitted`，填进 `--questions` 就能接着读。

- 图片存在数据库里，没有文件路径：`images` 只给出 ID、类型和大小，要图片本身用 `export_note`（它会写文件）。随问题附上的文件在 `files` 里，`inLibrary` 为 true 时 `path` 相对文献库文件夹，别的是原来的路径；都不复制。
- 不返回发给模型的提示词，也没有工具结果的全文：对话里只保存了每次调用的一行说明和一句结果。
- 首页上还没有建成文献库的对话不在 `openConversation` 里。「设置 › 通用 › 启动」的「回到上次的界面」关着时，三个 `open…` 都是 null。
- `wisp mcp --read-only` 里也有这个工具。窗口里的助手没有它。

## 定时同步

不开窗口时，可以让系统的计划任务（cron、launchd、Windows 任务计划程序）定期执行 `wisp sync_searches`，它只运行已经到期的检索式，并且只处理「自动更新」开着的文献库；开关关着时这条命令什么都不做，要用 `--force`。
