<p align="center">
  <img src="assets/branding/app-icon.png" width="96" alt="The Wisp Study app icon">
</p>

<h1 align="center">Wisp Study</h1>

<p align="center">
  <b>English</b> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <b>A local-first literature library: bring in the papers you have, or start from a search query; read, ask and write, and export a Word file with its citations done.</b><br>
  Drawn natively with Rust + GPUI. Your papers and PDFs stay on your computer, and each library is one folder.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-lightgrey" alt="Windows and macOS">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584?logo=rust" alt="Built with Rust and GPUI">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/xuzhougeng/WispStudy?color=green" alt="MIT license"></a>
  <a href="https://github.com/xuzhougeng/WispStudy/releases/latest"><img src="https://img.shields.io/github/v/release/xuzhougeng/WispStudy?color=blue" alt="Latest release"></a>
  <a href="https://github.com/xuzhougeng/WispStudy/releases"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fcitebox.app%2Fdownloads.json" alt="Downloads"></a>
  <a href="https://github.com/xuzhougeng/WispStudy/stargazers"><img src="https://img.shields.io/github/stars/xuzhougeng/WispStudy?style=flat&color=yellow" alt="GitHub stars"></a>
</p>

<p align="center">
  <a href="https://citebox.app/en/"><b>Home page</b></a> ·
  <a href="#install"><b>Install</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="https://citebox.app/en/tutorials/">Tutorials</a> ·
  <a href="docs/ZOTERO.md">Zotero import</a> ·
  <a href="docs/CLI.md">Command line and MCP</a> ·
  <a href="docs/DATA.md">Data and privacy</a> ·
  <a href="docs/DEVELOPMENT.md">Development</a>
</p>

<p align="center">
  <img src="docs/images/en/library.png" width="100%" alt="The Library page of Wisp Study: views and tags on the left, the paper list in the middle, the selected paper's details and notes on the right.">
</p>

> [!NOTE]
> Wisp Study is ready for everyday research: importing, reading, asking, writing and exporting to Word all work, from one end to the other. It is still updated often, and libraries made with an earlier version open as before.
>
> - **First time here**: follow the [tutorials](https://citebox.app/en/tutorials/) (also in the app: the book at the top right of the home page) and build a library from nothing; the later ones each cover one research task, such as close reading, extracting, writing a review, writing a paper, revising.
> - **Interface language**: English and Chinese; switch in “Settings › General › Interface language” (设置 › 通用 › 界面语言).
> - **A problem or an idea**: [open an issue](https://github.com/xuzhougeng/WispStudy/issues), or better, send a pull request.

## Two lines, both ending in a Word file with citations

People arrive in two ways: with papers of their own, or with a topic and nothing yet. Each line works by itself, and the second half of the road is the same.

**You have papers already: bring them in.** A library in EndNote or Zotero, a pile of PDFs on disk.

1. **Bring them in.** Drop an EndNote `.enl` library (with the PDFs it keeps), reference files downloaded anywhere or a folder of PDFs onto the window; a Zotero library is read straight from its local database. Records, tags, notes and PDFs come along and duplicates are skipped; a bare PDF has its title, authors and journal recognised. What you bring in yourself is in the list at once, with nothing to screen again. → [Bring in the papers you already have](https://citebox.app/en/tutorials/migrate.html)
2. **Organise, read, ask.** The list shows journal quartiles and impact factors, tags sit in the sidebar; the PDF is read beside it, with highlights, notes and a facing translation. Ask the whole library or one paper: a `[P3 p.5]` in an answer opens the PDF at that page. → [Read one paper closely](https://citebox.app/en/tutorials/read.html), [Ask the whole library](https://citebox.app/en/tutorials/ask.html)

**A topic from scratch: search first, then screen.** You have a question and no papers yet.

1. **Search.** Write down the topic; the assistant drafts queries for PubMed, Europe PMC, Crossref and arXiv and tries each one, you pick the ones that work and fetch in bulk, and they can be run again on a schedule.
2. **Screen.** What was fetched waits under Screening: the assistant reads every paper and gives a suggestion, a reason and a sentence quoted word for word from the text, and you confirm each one. When there are too many, decide some and let Learn handle the rest. → [Start from a topic](https://citebox.app/en/tutorials/start.html), [Too many results](https://citebox.app/en/tutorials/learn.html)
3. **Extract.** Read the included papers into a table: custom fields, filled in by the assistant and confirmed by you. → [Read a batch of papers into one table](https://citebox.app/en/tutorials/extract.html)

**Then the same road: write, and hand it over.**

- **Write.** Write the manuscript under Writing: cite a paper of the library at the caret, let the assistant find papers a sentence can cite, and every citation keeps the sentence it rests on; a review can be drafted by the assistant in stages. → [Write a paper](https://citebox.app/en/tutorials/write.html), [Write a review in stages](https://citebox.app/en/tutorials/review.html)
- **Hand it over.** Export to Word: citations in the journal's style, the reference list at the end; they can also be written as citations EndNote or Zotero recognises, so co-authors go on in Word. A Word manuscript with EndNote citations comes in with its citations too, to be written on here.

## Why Wisp Study

**🔒 Local-first: the papers are yours.** No account, no cloud. Each library is its own folder under the data directory, holding its database, PDFs and custom fields, so it can be backed up alone or copied away whole. Removing something only moves it to `removed/`; nothing is really lost. What leaves your computer is listed item by item in [Data and privacy](docs/DATA.md).

**🐋 Import broadly first, then let the assistant help you screen.** Save search queries for PubMed, Europe PMC, Crossref and arXiv and import in bulk. The assistant reads every paper and gives a suggestion, a reason, and one sentence quoted word for word from the text as evidence. A suggestion is only a suggestion: whether a paper is included is yours to confirm.

**💬 Answers carry sources, and the sources open.** Ask the whole library or a single paper. When the material is not enough, the assistant searches the full texts and reads them page by page on its own. A `[P3 p.5]` in an answer can be clicked: the PDF opens at that page with the quoted sentence highlighted.

**⚡ A native interface, not a web page.** The whole interface is drawn on the GPU by Rust and [GPUI](https://www.gpui.rs/): no WebView, no Electron. PDFs are rendered by [hayro](https://github.com/LaurenzV/hayro), in pure Rust, with no system PDF library.

## Install

Download from the [release page](https://github.com/xuzhougeng/WispStudy/releases/latest):

| Platform | File | Notes |
|---|---|---|
| **macOS**, Apple silicon | `WispStudy-v<version>-macos-arm64.dmg` | Signed with a Developer ID and notarized by Apple. Open it and drag Wisp Study into Applications |
| **macOS**, Intel | `WispStudy-v<version>-macos-x64.dmg` | As above |
| **Windows** 10 / 11 (x64), installer | `WispStudy-v<version>-windows-x64-setup.exe` | Installs for the current user (`%LOCALAPPDATA%\Programs\Wisp Study`), needs no administrator rights, Authenticode-signed |
| **Windows** 10 / 11 (x64), portable | `WispStudy-v<version>-windows-x64.zip` | Unzip and run `WispStudy.exe`; writes nothing to the registry, Authenticode-signed |
| **Linux** (x64) | `WispStudy-v<version>-linux-x64.tar.gz` | Unpack and run `wisp-study`; unsigned, and not tested on a real machine |

Wisp Study used to be called Wisp Paper. The old version's automatic update cannot find the renamed releases, so download the new version from the release page: the Windows installer replaces the old version in place; on macOS, once `Wisp Study.app` is installed you can delete the old `Wisp Paper.app`. Libraries and settings stay where they are, with nothing to migrate.

The command-line tool `wisp` ships in the package: next to the main program on Windows and Linux, at `Wisp Study.app/Contents/MacOS/wisp` on macOS.

Building from source needs Rust (the version is in `rust-toolchain.toml`; rustup installs it for you); on Windows it also needs the MSVC build tools.

```sh
git clone https://github.com/xuzhougeng/WispStudy
cd WispStudy
cargo run --release
```

To have a look first, generate a folder of demo data that does not touch your real library:

```sh
cargo run -p wisp_core --example seed -- /tmp/wisp-demo some.pdf
WISP_STUDY_HOME=/tmp/wisp-demo cargo run
```

### Building the exe on Windows

The exe has to be built on Windows; it cannot be cross-compiled from macOS or Linux. Install two things first (once):

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
winget install Rustlang.Rustup
```

The first installs the MSVC build tools (“Desktop development with C++”, Windows SDK included). The first time `cargo` runs in the repository, rustup installs the version named in `rust-toolchain.toml`.

For the exe alone, run in the repository root:

```powershell
cargo build --release -p wisp_study -p wisp_cli
```

This produces `target\release\wisp_study.exe` (the app, with no console window) and `target\release\wisp.exe` (the command line; `wisp mcp` is the MCP server). The icon and `assets/` are compiled into the exe, so no other files need to go with it.

To make the same packages as the release page, run `scripts/package-windows.ps1`:

```powershell
pwsh -File scripts/package-windows.ps1 -NoInstaller   # the portable zip only: dist\WispStudy-v<version>-windows-x64.zip
winget install JRSoftware.InnoSetup                   # for the installer, install Inno Setup 6 first
pwsh -File scripts/package-windows.ps1                # the zip plus dist\WispStudy-v<version>-windows-x64-setup.exe
```

`-Sign` signs with SSL.com eSigner and needs the `ESIGNER_*` variables set; it is for the release workflow, not for trying things locally. Before a manual run you can set `$env:WISP_STUDY_HOME="C:\tmp\wisp-test"` so that the library in `Documents\WispStudy` is not touched.

Asking, the library wizard, screening, translation and the model's sectioning on the Writing page need a model provider, set up in “Settings › AI”: the Claude API, an OpenAI-compatible chat/completions endpoint, or OpenAI's Responses. You can add several models and say which one asking, bulk screening, translation and tidying full text each use, and how hard each thinks.

## Features

- **Libraries**: several independent libraries, each with a name, a topic and an accent color.
- **Collect**: paste a DOI or PMID, drop in PDFs, EPUBs, Word, Markdown, text or web page files (all read, highlighted and annotated in the app), import reference files (BibTeX, RIS, EndNote, PubMed's .nbib and others, told by their content), or enter a record by hand; you can also [import from a local Zotero database](docs/ZOTERO.md) its records, tags, notes and downloaded PDFs. Deduplicated by DOI, PMID and title. Bulk imports show progress and a summary of the result. Records that come in bare (Google Scholar gives no DOI, abstract or pages) are completed many at once: they are looked up in Crossref, Europe PMC and arXiv, and you tick in a table what is written.
- **Organise**: search, filter, sort; reading status, inclusion decision, favorites, tags, notes; fields each library defines for itself; a trash; export to BibTeX, EndNote and CSV.
- **Citation graph**: the papers of a list as a graph of who cites whom, by year; what several of them cite and the library has not got stands out and is added in one click; a line shows the sentences one paper cites another in.
- **Saving notes**: “My notes” can be saved via Notion MCP, written to an [Obsidian vault](docs/OBSIDIAN.md), or exported as Markdown with images. Obsidian supports custom templates, linked PDF annotations, library indexes and optional two-way personal notes. The [desktop plugin](plugins/obsidian/README.md) is optional. On the Ask page you can pick earlier questions, preview them and save; the original notes and conversations stay. The assistant can call the same tools, see [exporting notes](docs/CLI.md#笔记保存与导出).
- **Search**: save search queries, try a search before running it, undo any run as a whole; scheduled updates are available, which also check the library’s papers for retractions. New papers wait in Screening and join the library's list only once you include them, so a broad search does not flood the library. A trial search, and each query the assistant drafts, is set beside the decisions you have made: how many included papers it finds, how many excluded ones it brings along.
- **Library wizard**: write down a topic, and the assistant drafts a few queries for each database and tries each one out; you pick the sound ones.
- **Screening**: the assistant reads several papers at once and gives inclusion suggestions with evidence from the text, and you confirm; a whole group can also be accepted as suggested. A title pass goes through many papers by their titles alone, several decided at once. There are three decisions: included (joins the list), excluded (kept only so a search does not bring it in again) and uncertain (waits for the next round). Once a part is screened, Learn compares the included papers with the excluded ones (authors, teams, terms, journals) and leads to the pending papers each difference fits; the assistant can rewrite the criteria from them.
- **Translation**: titles and abstracts translated in one click; translations are saved in the library.
- **Writing**: write a manuscript part by part (abstract, introduction, methods, results, discussion) with the sentences the library's papers wrote in that same part listed beside it: the openings of each paper before you start, and once you are writing, the sentences closest to the paragraph at hand; this works for Chinese text too. A sentence can be inserted as a citation, copied, or located in its PDF. PDFs in the library are read by layout and split into sections by their headings; where there are no headings to go by (a Nature introduction, say) a model can decide, and a model can read the pages of a scan. A manuscript can start from nothing, from an existing Word / Markdown file, or from a review the assistant wrote. It is written in Markdown or in LaTeX: a LaTeX manuscript shows its formatting as you write too, and the TeX on your computer sets its PDF. The assistant leaves comments and proposes changes like Word's review, for you to accept; the exported Word file is written back into the original, with comments, and changes can be recorded as tracked changes. There are two ways of writing, switched above the outline: in “I write” you write and the assistant helps beside you; in “Assistant writes” the outline is on the left, the conversation with the assistant in the middle and the manuscript on the right: the assistant looks up the papers and writes, you watch it write and edit by hand at any time, and every section can be turned back to an earlier version. When several people write one manuscript, every paragraph records who wrote it (the assistant included), the margin marks each person in their colour, and an author-contribution statement (CRediT) and an AI-use statement are written from those records. A manuscript can go to a co-author as a package: they write on in their own Wisp Study and send it back, and their changes arrive signed, as proposals in Comments for you to take or leave; a paragraph you both changed keeps both texts. Several people can also keep one library in step through a folder a sync service shares (OneDrive, iCloud Drive, a NAS): papers, PDFs, figures, the glossary and manuscripts are shared, while screening decisions and reading state stay each person's own. A group can also run `wisp serve` on one machine: each member connects with a token of their own, writes offline and syncs when connected, and the outline shows who is writing which section. A Word manuscript that comes from EndNote or Zotero has its citations tied to the library as it is imported; exported again, the citations are EndNote's or Zotero's fields (for EndNote with an `.enl` library beside the file), so the work goes on in Word with them.
- **Asking**: ask the library or a single paper; answers are laid out in Markdown. The sentences the assistant quotes are compared word for word with the original and the result is marked on the source; clicking a source highlights it in the PDF. When asking about one paper, the conversation and the PDF sit side by side, and text selected on the PDF or a region cut out as a picture goes straight into the question; text in an answer can be selected, copied and quoted. Type `/` for commands (search the full texts, find citations, write a review in stages, compare papers, check claim by claim); pictures can be pasted; conversations are kept as history and can be continued, and an answer can be saved as a note on the paper.
- **PDF**: read right in the detail panel, whose width can be dragged; zoom, fit width or fit page; select text, copy, take a screenshot; underline, highlight and attach notes. Annotations are saved as separate metadata and drawn over the page, and the assistant can read the text, the notes and where they are. A PDF that gives no text says why, and a model that can see can read its pages.
- **Translate files**: under “Tools” on the home page, drop in a PDF, Word, PowerPoint, EPUB or Markdown file and get the same file in another language, its layout kept, alone or bilingual; formulas, figures, tables and citations stay where they were.
- **PDF tools**: also under “Tools”, “PDF” lays out the pages of several PDFs together to merge, split, take out, turn and reorder them; no library is needed and the originals are never changed.
- **Convert files** under “Tools” turns PDFs into Word or PowerPoint files with editable text or full-page images. Exporting in the other direction uses LibreOffice or Microsoft Office for Windows. All conversion runs locally without a model.
- **Picture to SVG** has a model that can see redraw a PNG or JPEG as an editable vector drawing, correcting it against the original round after round; every round is shown, and you can stop at any time. Paste a picture under “Tools”, or use `/svg` in a conversation.
- **Compress files**: also under “Tools”, drop in PDF, Word, PowerPoint or Excel files and get a smaller copy beside each: pictures that are too large are scaled down, text and layout stay as they were.
- **Figures**: frame a figure or a table on a PDF and save it to Figures, under Favorites; the figure number and caption are read off the page, or a model can look at the picture and write a caption, tags and a reading of it. Find figures by tag and keyword, and go back to the page they came from in one click.
- **Find open full text**: look up open-access full texts in bulk for papers that have no PDF, and attach the downloads to their records; paywalls are not bypassed.
- **Command line and MCP**: without opening a window, `wisp` creates libraries, imports local PDFs / folders, reference files and Zotero, and reads and writes the same data folder; `wisp mcp` hands the same set of tools to an outside AI client, and so does the MCP server the app itself can run (Settings › General). Claude Code, Claude, Codex and WorkBuddy are connected there with one click; they can look at a PDF's pages and the figure library's figures (in a reader panel that turns pages, in WorkBuddy and other clients that show MCP Apps), and a `wisp-study://` link in their answer opens that page in the window. See [docs/CLI.md](docs/CLI.md) and [SKILL.md](SKILL.md).
- **Plugins**: give the assistant tools of your own, each a folder with a `plugin.json` and a script. The built-in `execute_code` lets the assistant write code and run it on your computer (calculations, statistics, plots shown right in the conversation) and install missing Python or R packages (pip, CRAN, Bioconductor); you choose the Python, the R, the R package library and the mirrors. It is off by default. After you manually approve three code requests, you can allow further runs in that conversation. It is also the template a new plugin starts from. One more is fetched when wanted, [`browser`](plugins/browser/README.md): the assistant works a real browser window of its own, to fetch full texts through your institution's subscriptions and to ask for papers on request sites. It does not come with the app: Settings › Customize › Plugins gives a setup prompt to hand to WispTerm, Claude Code or a tool like them, which fetches it from this repository and sets it up.
- **Phone**: paired with the computer, Wisp Study on a phone shows the libraries, papers, PDFs and earlier conversations on it and asks the computer's assistant; a source in an answer opens the PDF at its page. On an iPad or an unfolded phone the list and what it opened stand side by side; a tri-fold all open gives the list, the paper or conversation and its PDF a screen each. On the same Wi-Fi the phone connects to the computer directly, with no server; away from it, through a relay of your own: `wisp relay` on a server (which can be given a key, so that no one else can use it), or a Worker on a Cloudflare account. Everything between them is encrypted. The iPhone app is in testing ([TestFlight](https://testflight.apple.com/join/7JJQQ4c9)); the Android app is an APK with releases of its own: [the Android releases](https://github.com/xuzhougeng/WispStudy/releases?q=%22Wisp+Study+for+Android%22&expanded=true). See [the features](docs/FEATURES.md#手机在手机上看文献库问助手) (in Chinese).
- **Settings**: light / dark, rebindable shortcuts, a global proxy, one per model provider, and one for fetching full texts (none by default, so a publisher sees your campus network). Changes are saved as you make them.

The detail of each is in [docs/FEATURES.md](docs/FEATURES.md) (in Chinese).

## FAQ

### Can one paper be in several libraries? If I take notes in library A, can I see them in library B?

It can be in both, but the notes are not shared. Each library is an independent folder and deduplication happens within a library, so the same paper can be imported into A and into B. Each side holds a record of its own: notes, annotations, tags, reading status and the inclusion decision belong to the library they were made in and are not synchronised.

This is deliberate. A library stands for one topic, and the same paper is read differently under different topics: the notes you took on it in A may be of no use in B, and B may not even need its full text, just the abstract. So most of the time one paper belongs in one library.

If you cannot decide how to split, start with one library. For example a “Learning” library just for reading papers and picking things up: its topics can be a mix, told apart by tags. When one direction grows into a project of its own, create a new library and use “Move to library…” in a paper's right-click menu to move the relevant papers over; the PDF, the annotations and the conversations about the paper go with it. A paper both libraries need can be copied with “Copy to library…”, which leaves the original where it is.

### Why are there no groups (folders, collections) inside a library?

The library itself is the group. Inside it, use tags.

A folder asks a paper to live in exactly one place, and papers rarely divide that cleanly: does a paper that studies root hair development with single-cell sequencing go under “single-cell” or under “root hair”? The ugly duckling theorem (Watanabe, 1969) says just this: without prior assumptions, any two objects are in theory equally similar, and how to classify them depends entirely on which features you choose to weigh.

Tags do not ask for a single home. A paper can carry several; in the sidebar, tick more than one tag (or hold `⌘` / `Ctrl` and click) to keep only the papers that carry all of them, or hold `⌥` / `Alt` and click a tag to exclude it. On import from Zotero, collection paths become tags as well.

### Can two libraries be linked?

No, and this is deliberate too. From the start, a library was designed as an independent whole, with its own topic, inclusion criteria, tags and custom fields. Two libraries serve different goals and are best kept apart, so that one does not contaminate the other.

When a question does span several libraries, give it to the assistant on the home page: it can read every library on the shelf. Say “compare what libraries ‘A’ and ‘B’ have on …”, and it lists papers, searches the full texts and reads the originals in each; every source in its answer says which library it comes from, and a click opens that paper in the reading window, at the page cited, while the conversation stays where it is. The libraries are read-only from there: it changes none of them. And when you only need to point at one paper of another library, it need not be moved either: when asking the assistant, type `@` and a word of its title or an author, and the papers of the other libraries are listed last; pick one. The paper stays in its own library, the assistant reads it there, and nothing is added to this one. Not on the writing page: a manuscript is written from, and cites, only the papers of its own library, so what it needs is collected first.

What you have kept is one click away too: the star at the top right of the home page lists the starred papers, figures, methods and introductions of every library together, each saying which library it is in. It is a list to look through and go from: a click opens that library at that item, and each library's own Favorites still shows only its own.

So is what you wrote down while reading: each library's Notes lists the papers' notes and the comments, highlights and underlines on their PDFs as one list. A click opens the paper beside it at that place, a paper leads back to all of its notes, and the notebook after the star on the home page lists the notes of every library.

Reports tell you what is new. Per library you choose daily, weekly, monthly, quarterly or yearly ones, a longer one made out of the shorter: what your searches brought is set beside what the library holds (borne out, in question, new ground), with one paper to read first. Quotations and figures are checked against the papers, nothing new means no report, and with a Grok key of your own it also hears which papers people recommend on X. The reports of every library, and which come out, are set in one place from the home page.

Writing need not wait for a tidy library either: the pen beside the star lists every manuscript, and New manuscript starts one right away, with no library chosen. Have the assistant look things up as you write, then bind the manuscript to a library you already have (the manuscript, its conversations and the papers gathered go into it, and every paper of that library can be cited), or make a new library of what was gathered; an article that cites nothing can stay in no library.

### Why not one big library that holds every paper, as in Zotero?

You can make a single library, put everything in it and tell the papers apart by tags; one library can hold several manuscripts too. It is just not the use Wisp Study is designed around.

It is organised as one library, one topic: the topic description, the inclusion criteria, the saved queries and the custom fields all belong to a library, and the assistant goes by them when it drafts queries, screens and answers. With several directions mixed in one library, the topic cannot be specific and the criteria cannot be settled: a paper one project should include, another may need to exclude, and a paper has only one inclusion decision in a library.

The saved searches people rely on in a big library (papers already in it, gathered by a set of conditions) are not here: every library is one itself, as the next question says. When a question spans several libraries, give it to the assistant on the home page.

This is a trade-off, not a verdict on big libraries. Time is limited, and it goes into doing this one way well. If one big library is how you work, Zotero suits you better, and the two can be used together: keep your everyday papers in Zotero and, once a project takes shape, import the collections it needs into Wisp Study as a library.

### Why are there no saved searches (smart filters)?

Because every library is itself a saved search, and the papers in its list are what it found.

A saved search is a condition that stays, with the set of papers worked out from it whenever you look. In one big library, as in Zotero or Paperlib, everything is collected first, and saved searches then cut out an author's papers, a journal's or a direction's.

Wisp Study puts that condition on the library. A library has a topic description, inclusion criteria and saved queries: the queries look in PubMed, Europe PMC, Crossref and arXiv, on a schedule if you like; what they bring is judged in Screening by the criteria, and what is kept joins the list. The condition stays and the result keeps itself up to date, which is what a saved search is. And it searches not what you have already collected but everything in the databases: when that author publishes again, you do not have to import the paper first.

So one more saved search is one more library. To follow an author or a group, say: make a library, write its query by author (in PubMed `Zhang F[au]`; add an affiliation or a keyword where many share the name) and turn on automatic updates on the Search page. The several ways one person's name is printed on papers are for the database's author index to sort out, not a list of spellings for you to keep. A paper can be in several libraries at once, and a PDF copied to another library takes no more disk space.

A saved search inside a library would be a search kept inside the result of a search. To look at part of a library for a while, use the search box, the tags and the filter row; to keep a set, press “Tag these N…” at the right end of the filter row.

### Will a large library burn tokens and give worse answers? How should I set up my libraries?

What one question costs depends on the current list, not on the whole library, and it has a ceiling. When you ask the library, the scope is the papers shown in the list (as set by the view, tags, search and filters): the ones most relevant to the question are given as full records (title, abstract, notes), those that do not fit are given as titles only, and of the full texts only the few dozen pages most relevant to the question are sent. So the cost does not grow without limit as the library grows, though a long list does cost more than a short one. When the material is not enough, the assistant goes on to search the full texts and read pages itself.

The ceiling follows the model's context window: the material takes about a quarter of it at most, and the rest is left for the conversation. For a model whose context is set to 1M by hand the ceiling is about two hundred full records, eight hundred titles and forty pages of full text (measured on a library of a thousand papers in English, a first question of about 190,000 to 300,000 tokens, depending on how the model counts); left on Auto, a model with a large window gets a little under half of that, one with 200,000 about a quarter and one with 128,000 about a seventh, the papers further down are not given even by title, and the assistant looks them up with its tools. Auto knows the real window of the common models from a table that ships with the app, and takes one it does not know for 128K (200K for Claude, 1M for Gemini); to have the model read more, click the small ring under the conversation's box and choose a larger context.

Saving tokens and getting better answers are the same thing: narrow the scope first, then ask.

- Click a tag, switch to a view or search for a word, then ask: the model is given only that part of the library.
- If you care about one paper, ask in that paper's “Ask”: the model reads its full text.
- When the list is long, put words the papers themselves would use into the question (English terms for papers in English): which papers get a full record is ranked by how often those words appear in the title, abstract, tags and notes.
- To check, open “Papers” at the top of the conversation: it says for each paper whether the model was given the full record or only the title, and how many pages of full text. Sources in an answer can be opened, and the sentences the assistant quotes are compared word for word with the original. With a DeepSeek model, the line below an answer also says how many tokens the question used and roughly what it cost.

Some advice on setting up libraries:

- **One library, one goal**: a project, a review, a field you want to learn. Whether to split depends on whether the goals and inclusion criteria differ, not on the number of papers.
- **Write the topic well.** The assistant reads it when it drafts queries, screens and answers.
- **Import broadly first, then screen.** Under one screening goal each paper is read only once, the excluded ones go to the trash, and what remains is the scope of every later question. A clean library matters more than a small one.
- **Give the bulk work to a cheap model.** Which model screening, translation and tidying full text each use is set separately in “Settings › AI”; keep the strong one for asking.

### Can I add the paper I am reading in the browser straight to a library?

Yes, in two ways.

**Paste the address.** Copy the article page's address from the address bar (or the DOI on the page), go back to Wisp Study and press `Ctrl` / `⌘` + `V` on the paper list: it goes into the “Add by DOI / PMID / web address” dialog. Wisp Study opens the address once over your own network, looks up the title, authors and the rest by the DOI on the page, then downloads the PDF the page points to: on a campus network where the publisher opens downloads by IP, the PDF comes too. It does not sign in and carries none of the browser's cookies, so a PDF that needs your institution's sign-in in the browser, or a check the site puts up first, is out of its reach. The record is kept all the same: download the PDF in the browser and drag it into the window, and it is attached to that record.

**Wisp Bridge.** [Wisp Bridge](https://github.com/jarxunlai/wisp-bridge), written by [jarxunlai](https://github.com/jarxunlai), fills exactly that gap. It is a Tampermonkey script plus a small program that takes files only on your own computer, at `127.0.0.1:19421`. On a journal page, click the `W` at the bottom right and tick the files you want: it downloads the full-text PDF, supplementary tables and peer-review files through the session already signed in in your browser, and writes them into the library you choose. If the library already has the paper (by DOI, PMID or title) they are attached to it; otherwise a new record is made.

- Installing: Settings › Custom › Plugins has the steps one by one and checks whether it is running. On Windows, download the zip from its [releases](https://github.com/jarxunlai/wisp-bridge/releases), unzip it and run `install-autostart.ps1` (it then starts in the background when you log in); on macOS and Linux, build it from source with `cargo build --release`. Then add Tampermonkey to the browser (in Edge / Chrome, turn on “Allow User Scripts” in its extension details) and open `http://127.0.0.1:19421/wisp-study-bridge.user.js` to install the script. The full steps and troubleshooting are in its README.
- Once it has written to a library, the Wisp Study window notices when you come back to it and reads the library again, so the new papers and files show at once. Versions 0.25 and earlier do not: go back to the home page (`⌘` / `Ctrl` + `Shift` + `H`) and open the library again.
- It is a tool written by a user, not part of Wisp Study: look for how to use it, and report problems, in its own repository. To write such an extension yourself, what you can count on is in [Writing extensions](docs/EXTENSIONS.md) (in Chinese).

### Does copying a paper to another library take the PDF's disk space a second time?

No. The PDFs, attachments and figures that “Copy to library…” and “Move to library…” bring along share one copy of their data on the disk with the originals: each library's folder has a file of its own, and the data is stored once (a clone on macOS, a hard link on Windows). This needs both libraries on the same disk, which is the default; only where the disk cannot do it (another disk, an exFAT external drive, some network drives) is the file copied whole, as before.

Deleting either side leaves the other as it is. After a paper is copied from library A to library B, deleting library A altogether, or deleting that paper for good from A's trash, leaves the PDF in B; the data is freed from the disk only when the last library that uses it lets it go.

- Settings › Storage counts each library by itself, so a shared file is counted once in each. The libraries can add up to more than the disk really holds, and deleting one of them frees less than its line says.
- A library folder copied to another disk, exported as a `.wispstudy` file or synchronised by a cloud drive takes whole files along; nothing is missing.
- On Windows, the two files of a hard link are one file: another program that rewrites and saves a PDF inside a library folder changes it in both libraries. Wisp Study itself never rewrites a stored file; annotations are kept in the database.
- Earlier versions copied the whole file, and the two copies they left are not merged afterwards.

## Documentation

Apart from the tutorials, the documents below are in Chinese.

| | |
|---|---|
| [Tutorials](https://citebox.app/en/tutorials/) | Forty-one tutorials written around research tasks, with screenshots: building a library, screening too many results with Learn, talking first and building later, exploring a direction on a canvas, migrating, reading just one PDF, merging and splitting PDFs, close reading, reading Word files, web pages and EPUBs, mind maps, reading side by side, following the references, listening to a paper, group-meeting slides, web slides that open the paper at a click, asking, picking papers by impact factor and quartile, extracting, gathering your notes in one place, bringing them into Obsidian, writing a review, writing a paper, writing in LaTeX, writing directly vs in Wisp Study, revising, writing with a co-author, translating a Chinese draft into English, refereeing a manuscript, putting several manuscripts in order, redrawing an old figure as vectors, keeping up with new papers, a weekly report on them, going on in another AI client, several topics at once, sharing a library with a group, letting the assistant remember your habits, browsing and asking on your phone, reaching your computer from your phone when away |
| [A library, start to finish](docs/TUTORIAL.md) | The original record of building a “plant single-cell transcriptomics” library from nothing (v0.2.0) |
| [Features in detail](docs/FEATURES.md) | What each page can do |
| [Data and privacy](docs/DATA.md) | Where the files are, and what leaves your computer |
| [Command line and MCP](docs/CLI.md) | How to use `wisp`, the list of tools, MCP configuration |
| [Writing plugins](docs/PLUGINS.md) | Tools of your own for the assistant: `plugin.json`, what a call is given and answers, the built-in `execute_code`, the fetched `browser` |
| [Agent skill](SKILL.md) | The `SKILL.md` for outside agents: what is supported, the steps of building a library and importing, command examples |
| [Development](docs/DEVELOPMENT.md) | Building, testing, code structure |

## Acknowledgements

The literature side is ported from [BiblioCell](https://github.com/xuzhougeng/BiblioCell) (its datasets and web version are not ported); the app's structure and the way Markdown in answers is read follow [quiet-md](https://github.com/s1dashu/quiet-md).

## License

The code is released under the [MIT](LICENSE) license. Bundled third-party code and assets are listed in [THIRD_PARTY.md](THIRD_PARTY.md).
