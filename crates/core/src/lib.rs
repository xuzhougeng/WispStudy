//! Wisp Study's library engine. No GPUI in here: everything can be compiled
//! and tested on its own (`cargo test -p wisp_core`).
//!
//! - `model`    papers, custom field definitions, attachments, normalisation
//! - `libraries` the independent libraries under the data folder
//! - `store`    one library on disk: a SQLite file plus `papers/`
//! - `filter`   search, filters, sorting and the sidebar counts
//! - `import`   readers of reference files (BibTeX, RIS, EndNote, PubMed and others)
//! - `ink`      a handwritten signature taken off a photograph or a picture of it: the ink alone, nothing of the paper
//! - `inplace`  工具 › 翻译: a Word file, slides, Markdown or a PDF with its words in another language and everything else of it as it was
//! - `zotero`   read-only local Zotero import, with notes, tags and PDF copies
//! - `export`   BibTeX and CSV writers
//! - `archive`  a whole library in one `.wispstudy` file (a gzipped tar) for another Wisp Study, and taking one in
//! - `extension` what a program outside the window may count on: the contract's version, the file that says where `wisp` is
//! - `extract`  提取: a model's proposals for the custom fields of a paper, each with a sentence of the source
//! - `figure`   图片库: pieces of PDF pages kept as pictures, and the caption a page gives each
//! - `glance`   a PDF only looked at: whether nothing was done in the conversation made for it, and taking that away
//! - `epub`     a book in EPUB: its record, contents, words and pictures, and the pages it is counted by
//! - `elsewhere` the PDFs other libraries hold of papers this one has without, and one brought here on the same bytes
//! - `excerpt`  方法库 and 导言库: methods and introductions kept in a paper's own words, leading back to their page
//! - `journals` 期刊分区与影响因子: the JCR, 中科院 and 新锐 tables the app carries, and finding a paper's journal in them
//! - `lookup`   Crossref / Europe PMC records → `Paper`
//! - `fulltext` page text of a stored PDF
//! - `pdftext`  that text read off a PDF's glyphs, with the breaks the page shows
//! - `pdfpages` a new PDF out of pages of others: joined, taken apart, turned, pages left out with all they held
//! - `citeref`  the numbers, or names with years, a paper's text cites its reference list by, each led to the entries it means
//! - `citegraph` 引文图: which papers of a library cite which, and what they cite together that it has not got
//! - `citecheck` 引文核查: a sentence held against the works it cites, waiting until their full texts are there
//! - `pdflink`  where a PDF's links lead, and what a reader is told of an address before it is opened
//! - `handles`  a rectangle chosen on a PDF page (a box, a mark, a frame): its eight handles, sizing and moving it
//! - `structure` that text sorted into the parts of a paper and cut into sentences, for 写作
//! - `cite`     citations in a manuscript: keys, finding them, the reference list and BibTeX
//! - `headings` headings guessed by their look in a Word file without heading styles, for the person to confirm
//! - `vectorize` 转成 SVG: a picture drawn anew as an SVG by a model that sees, looks at what it drew and corrects it, round after round
//! - `pptx`     slides written as a PowerPoint file: what is on a slide is said, where it stands is decided here
//! - `docx`     Word files for 写作: read into paragraphs and comments, written again with the text as it stands and its comments
//! - `bilingual` 译文对照: a manuscript's blocks set beside their translation, citations kept out of what is sent
//! - `glossary` 术语表: the library's terms and how each is translated, the ones a text holds put into its request, a translation looked over with no model
//! - `versions` 换个说法 and 译成…: three versions of the words in one answer, read back whatever shape the model gives them
//! - `discuss`  讨论本句: a sentence of a version talked over with a model, what each turn tells it, the sentences it wrote anew read from its answer
//! - `changes`  署名: members, devices and the change record of every write to what is shared, each block signed
//! - `comment`  批注: remarks on words of a manuscript, the person's, the assistant's and those a Word file came with
//! - `roundtrip` 稿件往返包: one manuscript with what it cites and its change records, sent out and taken back as signed proposals
//! - `revise`   an assistant's changes to a section of a manuscript: where each goes, and the words to light up
//! - `markdown` the Markdown of an answer → blocks to draw
//! - `preview`  a manuscript's 预览 tied to its text: words selected there found where they are written, a comment's words where they are drawn
//! - `panes`    分栏: the reading area as columns on an eight-unit grid, and what a window of a given width shows of a layout
//! - `table`    副表: a table kept as a file (`.xlsx`, `.csv`, `.tsv`) read row by row, for the tool `read_table`
//! - `pasted`   long text pasted into a conversation: folding moderately long messages, saving very long ones as local files, and reading / grepping them
//! - `ai`       context building, request bodies and stream parsing for 文献库提问
//! - `asr`      语音输入: speech-to-text audio preparation and request/response handling
//! - `podcast`  播客: a paper talked over by two hosts, the script asked of a model and its sound kept as WAV
//! - `playback` the player of 朗读 and 播客: speeds, seeking, where a kept podcast goes on, speech played faster at the same pitch
//! - `speech`   朗读: a paper's text in pieces for DeepSeek's speech service, and the sound it sends
//! - `screening` the person's side of 筛选: the keys, a round of papers one by one, suggestions confirmed together
//! - `sources`  literature database searches: URLs to ask, records read from the replies
//! - `citedby`  被引: the works that cite a paper, as OpenAlex counts and lists them
//! - `openaccess` where a paper's full text can be had for free: addresses to ask, candidates read from the replies
//! - `openlink` `wisp-study://` links an agent outside writes beside what it cites, which open the window at that paper and page
//! - `share`    共享文件夹: a library kept in step through a shared folder, each device appending its own change records there
//! - `serve`    `wisp serve`: a group's own server, tokens and roles, one order of the change records, who writes in which section
//! - `relay`    `wisp relay`: the mailbox between a phone and a computer, rooms of sealed frames in memory
//! - `remote`   手机: a pairing's keys, sealing and opening frames, the link a phone pairs by, and what the desk answers a phone
//! - `settings` settings.json, and where it and the libraries live
//! - `storage`  存储空间: what each library takes on the disk, and what in it takes the space
//! - `tools`    what an agent can do with a library: the one table behind the command line, MCP and the assistant
//! - `media`    视频和音频: which attachments the window plays itself on which system, and the sums of its player
//! - `mcp`      the Model Context Protocol replies for those tools
//! - `memory`   记忆: the person's conventions for the assistant, 关于我 as Markdown files and 关于这个文献库 as rows, and what a conversation is given of them
//! - `mention`  @ in the assistant's question box: tokens naming a paper or a library, what the popup offers, what the model is told
//! - `offer`    a card of buttons the assistant puts under its answer, run only when the person presses one
//! - `connect`  接入 AI 客户端: `wisp mcp` written into the MCP settings of Claude Code, Claude, Codex and WorkBuddy
//! - `connector` the person's own MCP servers the assistant may call; `oauth` signing in to one in the browser
//! - `update`   which release is the newest, and whether it is newer than this build

pub mod adjust;
pub mod ai;
pub mod annotation;
pub mod annotin;
pub mod annotpdf;
pub mod archive;
pub mod asr;
pub mod audit;
pub mod bilingual;
pub mod bridge;
pub mod browser;
pub mod bulletin;
pub mod changes;
pub mod convert;
pub mod cite;
pub mod citefields;
pub mod citecheck;
pub mod citedby;
pub mod citegraph;
pub mod citeref;
pub mod citekeys;
pub mod citeline;
pub mod citeplace;
pub mod citetype;
pub mod collected;
pub mod citefind;
pub mod comment;
pub mod compact;
pub mod complete;
pub mod compose;
pub mod connect;
pub mod connector;
pub mod contexts;
pub mod csl;
pub mod discuss;
pub mod copied;
pub mod doclayout;
pub mod docx;
pub mod elsewhere;
pub mod endnote;
pub mod explore;
pub mod explore_check;
pub mod explore_shelf;
pub mod export;
pub mod epub;
pub mod excerpt;
pub mod extension;
pub mod extract;
pub mod facing;
pub mod figfind;
pub mod figref;
pub mod figreport;
pub mod follow;
pub mod figure;
pub mod filter;
pub mod find;
pub mod floating;
pub mod flowing;
pub mod fulltext;
pub mod glance;
pub mod glossary;
pub mod guandan;
pub mod habit;
pub mod handles;
pub mod headings;
pub mod imagegen;
pub mod import;
pub mod ink;
pub mod inplace;
pub mod journals;
pub mod judge;
pub mod layouts;
pub mod latex;
pub mod learn;
pub mod libraries;
pub mod linkcite;
pub mod lan;
pub mod lookup;
pub mod manuscript;
pub mod tex;
pub mod texrun;
pub mod threeway;
pub mod markdown;
pub mod math;
pub mod mcp;
pub mod media;
pub mod memory;
pub mod mention;
pub mod mermaid;
pub mod mindmap;
pub mod offer;
pub mod model;
pub mod notebook;
pub mod notes;
pub mod obsidian;
pub mod ocr;
pub mod omml;
pub mod oauth;
pub mod openaccess;
pub mod openlink;
pub mod page_color;
pub mod pagemap;
pub mod panes;
pub mod organise;
pub mod passage;
pub mod pasted;
pub mod pptx;
pub mod preview;
pub mod pdflink;
pub mod play;
pub mod pdfnav;
pub mod pdfpages;
pub mod pdftext;
pub mod plugin;
pub mod provider;
pub mod provider_text;
pub mod quoting;
pub mod referee;
pub mod relay;
pub mod relocate;
pub mod delivery;
pub mod derive;
pub mod remote;
pub mod reflist;
pub mod restyle;
pub mod retraction;
pub mod retrieval;
pub mod review;
pub mod roundtable;
pub mod revise;
pub mod roundtrip;
pub mod screening;
pub mod screening_record;
pub mod screens;
pub mod playback;
pub mod podcast;
pub mod speech;
pub mod selection;
pub mod serve;
pub mod settings;
pub mod share;
pub mod shelf_find;
pub mod shrink;
pub mod sight;
pub mod skill;
pub mod socket;
pub mod slideref;
pub mod software;
pub mod sources;
pub mod standin;
pub mod storage;
pub mod table;
pub mod tablepic;
pub mod typeset;
pub mod taglook;
pub mod talks;
pub mod tidy;
pub mod template;
pub mod store;
pub mod structure;
pub mod time;
pub mod tint;
pub mod tracking;
pub mod trim;
pub mod transfer;
pub mod tools;
pub mod tour;
pub mod tutorial;
pub mod translation;
pub mod update;
pub mod vectorize;
pub mod versions;
pub mod usage;
pub mod webpage;
pub mod websearch;
pub mod webshare;
pub mod werewolf;
pub mod wordxml;
pub mod written;
pub mod xmind;
pub mod xposts;
pub mod zotero;
