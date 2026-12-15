//! 记忆 in the window (`wisp_core::memory`): 设置 › 记忆, where the memories of 关于我 and of the open library are read,
//! changed, switched off, forgotten and typed in, with the one switch for all of it, and what was counted of the
//! person and taken (`habit.rs`); the card's 记住, the only other way a memory is made (a model proposes, the person
//! decides), and its buttons for what has a home of its own (术语表, the manuscript's requirement, the screening
//! goal), each kept there, and 替换这条记忆 for one said again; and the line under the last answer of a conversation
//! that says how many memories it was given, which opens to them. A memory long unused is faded and listed last, never
//! switched off for it; each says whether 写作 is given it too (写作时也带上). 整理 is `tidy.rs`.

use crate::app::{Cmd, Talk, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::settings::{SettingsPage, group, note, switch};
use crate::theme::{Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;
use wisp_core::memory::{self, Memory, Origin, Scope};

/// What 记忆 can be told.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// The page's switch: memory on or off for every conversation.
    Switch,
    /// A field's 添加: what it holds, kept in that scope.
    Add(Scope),
    /// A row's pencil: its words in a field.
    Edit(Scope, String),
    /// The field's 保存.
    Save,
    /// The field's 取消, or Esc in it.
    Cancel,
    /// A row's switch.
    Off(Scope, String, bool),
    /// A row's bin.
    Forget(Scope, String),
    /// A row's source: the conversation it was said in, at the thing said.
    Go(Origin),
    /// The card's 记住: the sentence, kept in that scope, said in that conversation, given to 写作 too or not.
    Keep(Talk, String, Scope, bool),
    /// The card's 替换这条记忆: the memory as the model copied it, the sentence in its place, given to 写作 too or not.
    Replace(Talk, String, String, bool),
    /// The switch 写作时也带上 on the card, under its n-th button.
    OfferWriting(Talk, usize),
    /// A row's 写作时也带上.
    Writing(Scope, String, bool),
    /// 整理 (`tidy.rs`).
    Tidy(crate::tidy::Do),
    /// The card's 记进术语表: a row of the library's glossary, its Chinese side and the other (`offer::KINDS`).
    Term(String, String),
    /// The card's 记成这份稿件的要求: a line added to the requirement of the manuscript on show.
    Requirement(String),
    /// The card's 加进筛选标准: a line added to the library's screening goal.
    Criteria(String),
    /// The line under an answer, opened or closed.
    Shown(Talk),
}

/// What 设置 › 记忆 holds while it is open: the memories as last read (never read while drawing), the two fields that
/// add one, and the row whose words are being changed.
pub(crate) struct Fields {
    pub(crate) mine: Vec<Memory>,
    pub(crate) library: Vec<Memory>,
    /// 整理 asked for, while its proposals are not all answered (`tidy.rs`).
    pub(crate) tidy: Option<crate::tidy::Tidying>,
    add_mine: Entity<TextInput>,
    add_library: Entity<TextInput>,
    editing: Option<(Scope, String, Entity<TextInput>)>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    /// The folder 关于我 is kept in, beside the settings file.
    pub(crate) fn memory_dir(&self) -> PathBuf {
        memory::folder(&wisp_core::settings::settings_file())
    }

    /// Whether the open library has memories of its own: a conversation of the home page is no library yet.
    fn memory_library(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| !lib.info.draft)
    }

    pub(crate) fn memory_do(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Edit(scope, id) => {
                let Some(text) = self.memories_listed(scope).iter().find(|memory| memory.id == id).map(|memory| memory.text.clone()) else { return };
                let input = cx.new(|cx| TextInput::new(t("一句以后照做的话"), cx).with_text(&text));
                let typed = cx.subscribe(&input, |this, _, event: &InputEvent, cx| match event {
                    InputEvent::Submit => this.memory_change(Do::Save, cx),
                    InputEvent::Cancel => this.memory_change(Do::Cancel, cx),
                    _ => {}
                });
                input.read(cx).focus(window);
                if let Some(fields) = self.settings_view.as_mut().and_then(|view| view.memory.as_mut()) {
                    fields.editing = Some((scope, id, input));
                    fields._subscriptions.truncate(2);
                    fields._subscriptions.push(typed);
                }
                cx.notify();
            }
            Do::Go(origin) => {
                self.close_settings(window, cx);
                self.talks_go(crate::talks::Goto { library: origin.library, conversation: origin.conversation, paper: origin.paper, at: Some(origin.item) }, window, cx);
            }
            what => self.memory_change(what, cx),
        }
    }

    /// What 记忆 is told that needs no window: a field's Enter and Esc come here too.
    pub(crate) fn memory_change(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Edit(..) | Do::Go(_) => return,
            Do::Switch => {
                self.settings.memory_off = !self.settings.memory_off;
                self.save_settings(cx);
            }
            Do::Add(scope) => {
                let Some(fields) = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()) else { return };
                let input = if scope == Scope::Me { fields.add_mine.clone() } else { fields.add_library.clone() };
                let text = input.read(cx).text().to_string();
                if text.trim().is_empty() { return }
                if self.keep_memory(&text, scope, None, false, cx) { input.update(cx, |input, cx| input.set_text("", cx)) }
            }
            Do::Save => {
                let Some((scope, id, input)) = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()).and_then(|fields| fields.editing.clone()) else { return };
                let text = input.read(cx).text().to_string();
                if !self.memory_reword(scope, &id, &text, cx) { return }
                if let Some(fields) = self.settings_view.as_mut().and_then(|view| view.memory.as_mut()) { fields.editing = None }
                self.tend_memories(cx);
            }
            Do::Cancel => {
                if let Some(fields) = self.settings_view.as_mut().and_then(|view| view.memory.as_mut()) { fields.editing = None }
            }
            Do::Off(scope, id, off) => {
                let done = match scope {
                    Scope::Me => memory::set_mine_off(&self.memory_dir(), &id, off),
                    Scope::Library => match self.lib.as_mut() {
                        Some(lib) => lib.store.set_memory_off(&id, off),
                        None => return,
                    },
                };
                if let Err(err) = done { self.fail(format!("{err:#}"), cx) }
                self.tend_memories(cx);
            }
            Do::Forget(scope, id) => {
                let done = match scope {
                    Scope::Me => memory::forget_mine(&self.memory_dir(), &id).map(|_| ()),
                    Scope::Library => match self.lib.as_mut() {
                        Some(lib) => lib.store.forget_memory(&id),
                        None => return,
                    },
                };
                match done {
                    Err(err) => self.fail(format!("{err:#}"), cx),
                    Ok(()) => self.say(t("已忘掉这条记忆：它被移到 removed 文件夹里，不再带给助手。"), cx),
                }
                self.tend_memories(cx);
            }
            Do::Keep(talk, text, scope, writing) => {
                let origin = self.memory_origin(talk);
                if self.keep_memory(&text, scope, origin, writing, cx) { self.say(tf!("已记住：{text}", "Remembered: {text}"), cx) }
            }
            Do::Replace(talk, old, text, writing) => self.replace_memory(talk, &old, &text, writing, cx),
            Do::OfferWriting(talk, n) => {
                if let Some(action) = self.lib.as_mut().and_then(|lib| lib.chat_mut(talk).offer.as_mut()).and_then(|(_, offer)| offer.actions.get_mut(n)) { action.writing = !action.writing }
            }
            Do::Writing(scope, id, writing) => {
                let done = match scope {
                    Scope::Me => memory::set_mine_writing(&self.memory_dir(), &id, writing),
                    Scope::Library => match self.lib.as_mut() {
                        Some(lib) => lib.store.set_memory_writing(&id, writing),
                        None => return,
                    },
                };
                if let Err(err) = done { self.fail(format!("{err:#}"), cx) }
                self.tend_memories(cx);
            }
            Do::Tidy(what) => self.tidy_do(what, cx),
            // What has a home of its own is kept there, not as a memory: the window writes it on the person's press.
            Do::Term(zh, other) => {
                let Some(language) = self.lib.as_ref().filter(|lib| !lib.info.draft).map(|lib| lib.glossary_language().to_string()) else { return };
                self.glossary_record(zh, other, language, cx);
            }
            Do::Requirement(line) => {
                self.requirement_add(&line, cx);
            }
            Do::Criteria(line) => {
                self.criteria_add(&line, cx);
            }
            Do::Shown(talk) => {
                if let Some(lib) = self.lib.as_mut() {
                    let chat = lib.chat_mut(talk);
                    chat.remembered_open = !chat.remembered_open;
                }
            }
        }
        cx.notify();
    }

    /// A memory's words changed where it is kept; false, with the reason said, when they were not.
    pub(crate) fn memory_reword(&mut self, scope: Scope, id: &str, text: &str, cx: &mut Context<Self>) -> bool {
        let saved = match scope {
            Scope::Me => memory::set_mine_text(&self.memory_dir(), id, text),
            Scope::Library => match self.lib.as_mut() {
                Some(lib) => lib.store.set_memory_text(id, text),
                None => return false,
            },
        };
        if let Err(err) = saved {
            self.fail(format!("{err:#}"), cx);
            return false;
        }
        true
    }

    /// Where a card of a conversation was said: the conversation and the last of its items.
    fn memory_origin(&self, talk: Talk) -> Option<Origin> {
        self.lib.as_ref().map(|lib| {
            let chat = lib.chat(talk);
            let paper = if talk == Talk::Paper { lib.talk_papers().first().cloned().unwrap_or_default() } else { String::new() };
            Origin { library: lib.info.id.clone(), conversation: chat.id.clone(), paper, item: chat.messages.len().saturating_sub(1) }
        }).filter(|origin| !origin.conversation.is_empty())
    }

    /// The memories on now, of 关于我 and of the open library: those a card's 替换 may mean.
    fn memories_on(&self) -> Vec<Memory> {
        let library = self.lib.as_ref().filter(|lib| !lib.info.draft).map(|lib| lib.store.memories().unwrap_or_default()).unwrap_or_default();
        memory::mine(&self.memory_dir()).into_iter().chain(library).filter(|memory| !memory.off).collect()
    }

    /// The card's 替换这条记忆: the sentence kept in the home of the memory it replaces (given to 写作 if that was), and
    /// that memory forgotten the way 忘掉 does. One not found any more (changed or forgotten since) leaves the sentence
    /// kept as a new memory about the person, which the toast says.
    fn replace_memory(&mut self, talk: Talk, old: &str, text: &str, writing: bool, cx: &mut Context<Self>) {
        let on = self.memories_on();
        let origin = self.memory_origin(talk);
        let Some(replaced) = memory::same_words(&on, old).cloned() else {
            if self.keep_memory(text, Scope::Me, origin, writing, cx) { self.say(tf!("没有找到要替换的那一条，已记成新的一条：{text}", "The memory to replace was not found; kept as a new one: {text}"), cx) }
            return;
        };
        if !self.keep_memory(text, replaced.scope, origin, writing || replaced.writing, cx) { return }
        // The same words kept again are that memory: nothing to forget.
        if memory::cleaned(text).is_ok_and(|text| text == replaced.text) { return }
        let forgotten = match replaced.scope {
            Scope::Me => memory::forget_mine(&self.memory_dir(), &replaced.id).map(|_| ()),
            Scope::Library => match self.lib.as_mut() {
                Some(lib) => lib.store.forget_memory(&replaced.id),
                None => return,
            },
        };
        match forgotten {
            Err(err) => self.fail(format!("{err:#}"), cx),
            Ok(()) => self.say(tf!("已替换：「{}」换成了「{text}」，原来那条移到了 removed 文件夹。", "Replaced “{}” with “{text}”; the old one is in the removed folder.", replaced.text), cx),
        }
        self.tend_memories(cx);
    }

    /// Keep a memory where it belongs, given to 写作 too when `writing`; true when it was kept. One made from a
    /// conversation that is going on is told with its next question, its snapshot having been taken before
    /// (`Chat::remembered_later`).
    pub(crate) fn keep_memory(&mut self, text: &str, scope: Scope, origin: Option<Origin>, writing: bool, cx: &mut Context<Self>) -> bool {
        let by = self.settings.member.clone();
        let kept = match scope {
            Scope::Me => memory::add_mine(&self.memory_dir(), text, origin.clone(), &by, writing),
            Scope::Library if !self.memory_library() => Err(anyhow::anyhow!(t("关于文献库的记忆要在文献库里记。"))),
            Scope::Library => match self.lib.as_mut() {
                Some(lib) => lib.store.add_memory(text, origin.clone(), &by, writing),
                None => return false,
            },
        };
        let memory = match kept {
            Ok(memory) => memory,
            Err(err) => {
                self.fail(format!("{err:#}"), cx);
                return false;
            }
        };
        // Told to every conversation of the library begun before it that is still given memories.
        if !self.settings.memory_off && let Some(lib) = self.lib.as_mut() {
            for talk in [Talk::Library, Talk::Paper, Talk::Write] {
                let chat = lib.chat_mut(talk);
                if chat.ctx.is_some() && !chat.remembered.iter().chain(&chat.remembered_later).any(|known| known.text == memory.text) { chat.remembered_later.push(memory.clone()) }
            }
        }
        self.tend_memories(cx);
        true
    }

    fn memories_listed(&self, scope: Scope) -> &[Memory] {
        match self.settings_view.as_ref().and_then(|view| view.memory.as_ref()) {
            Some(fields) if scope == Scope::Me => &fields.mine,
            Some(fields) => &fields.library,
            None => &[],
        }
    }

    /// 设置 › 记忆 opened, or a memory changed: the memories read again, those long unused after the rest
    /// (`memory::listed`), the fields made when the page first needs them.
    pub(crate) fn tend_memories(&mut self, cx: &mut Context<Self>) {
        let now = wisp_core::time::now_iso();
        let mut mine = memory::mine(&self.memory_dir());
        let mut library = self.lib.as_ref().filter(|lib| !lib.info.draft).map(|lib| lib.store.memories().unwrap_or_default()).unwrap_or_default();
        memory::listed(&mut mine, &now);
        memory::listed(&mut library, &now);
        let Some(view) = self.settings_view.as_mut() else { return };
        if view.page != SettingsPage::Memory { return }
        match view.memory.as_mut() {
            Some(fields) => (fields.mine, fields.library) = (mine, library),
            None => {
                let add_mine = cx.new(|cx| TextInput::new(t("例如：回答用中文，术语后括注英文"), cx));
                let add_library = cx.new(|cx| TextInput::new(t("例如：只关心拟南芥的根，不看其他物种"), cx));
                let subscriptions = [(&add_mine, Scope::Me), (&add_library, Scope::Library)]
                    .into_iter()
                    .map(|(input, scope)| {
                        cx.subscribe(input, move |this, _, event: &InputEvent, cx| {
                            if *event == InputEvent::Submit { this.memory_change(Do::Add(scope), cx) }
                        })
                    })
                    .collect();
                view.memory = Some(Fields { mine, library, tidy: None, add_mine, add_library, editing: None, _subscriptions: subscriptions });
            }
        }
    }

    /// 设置 › 记忆.
    pub(crate) fn memory_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(fields) = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()) else { return div().into_any_element() };
        let on = !self.settings.memory_off;
        let in_library = self.memory_library();
        let width = self.column_width(window).max(320.);
        // What would not fit in what a conversation is given, said here: the snapshot is a pure reckoning.
        let left_out = memory::snapshot(&fields.mine, in_library.then_some(fields.library.as_slice()), false, memory::ROOM).left_out;
        let switch_row = crate::settings::row(
            t("使用记忆"),
            Some(t("开启后，每次开始对话时把下面开着的记忆交给助手；你说「以后都……」「记住……」时，助手会在回答下面提议记下一条，按「记住」才会记下。记忆会随问题一起发给所配置的模型服务。").into()),
            switch("memory-on", on).on_click(self.on(Cmd::Memory(Do::Switch), cx)),
        );
        let library_name = self.lib.as_ref().map(|lib| lib.info.name.clone()).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(24.))
            .child(group(None, [Some(switch_row.into_any_element()), self.tidy_row(fields, cx)].into_iter().flatten().collect()))
            .children(self.tidy_proposals(fields, cx))
            .child(
                group(Some(t("关于我")), self.memory_rows(Scope::Me, &fields.mine, &fields.add_mine, width, window, cx))
                    .child(div().flex().w_full().items_start().gap(px(12.)).child(note(t("在所有文献库里都带上。每条是记忆文件夹里的一个 Markdown 文件，可以直接打开修改；不随文献库导出或共享。")).flex_1().min_w_0()).child(div().flex_none().child(crate::settings::button("memory-reveal", ui::reveal_label()).on_click(self.on(Cmd::RevealDir(self.memory_dir()), cx))))),
            )
            .when(in_library, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .gap(px(8.))
                        // A caption of its own: it names the library, which `group`'s fixed captions cannot.
                        .child(crate::settings_find::marked(div().px(px(4.)).rounded(px(6.)).font_weight(FontWeight::SEMIBOLD).text_color(Theme::text_secondary()), t("关于这个文献库")).child(tf!("关于这个文献库「{library_name}」", "About this library “{library_name}”")))
                        .child(group(None, self.memory_rows(Scope::Library, &fields.library, &fields.add_library, width, window, cx)))
                        .child(note(t("只在这个文献库里带上，随文献库一起保存；共享的文献库里，每位成员记下的都会给所有成员。"))),
                )
            })
            .children(self.habit_rows(cx))
            .when(on && left_out > 0, |d| d.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .px(px(4.))
                    .text_size(text_px(12.))
                    .line_height(text_px(18.))
                    .child(div().text_color(Theme::warning()).child(tn!("开着的记忆超过了一次对话能带的量（约 1,500 token），最近没有用到的 {n} 条这次没有带上。", "The memories on are more than one conversation is given (about 1,500 tokens): {n} not used lately are left out.", left_out, "memory")))
                    // Where room is made: merging what says one thing twice, settling what contradicts.
                    .when(fields.tidy.is_none(), |d| d.child(div().id("memory-left-out-tidy").flex_none().cursor_pointer().text_color(Theme::accent()).hover(|s| s.underline()).on_click(self.on(Cmd::Memory(Do::Tidy(crate::tidy::Do::Start)), cx)).child(t("整理记忆")))),
            ))
            .into_any_element()
    }

    /// The rows of one scope: each memory, then the field that adds one.
    fn memory_rows(&self, scope: Scope, memories: &[Memory], add: &Entity<TextInput>, width: f32, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let editing = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()).and_then(|fields| fields.editing.as_ref());
        let key = scope.key();
        let now = wisp_core::time::now_iso();
        let mut rows: Vec<AnyElement> = memories.iter().enumerate().map(|(i, memory)| {
            if let Some((_, _, input)) = editing.filter(|(at, id, _)| *at == scope && *id == memory.id) {
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(16.))
                    .py(px(10.))
                    .child(div().w(px((width - 34.).max(200.))).child(ui::field(input, window, cx)))
                    .child(div().flex().justify_end().gap(px(8.))
                        .child(ui::ghost_button(SharedString::from(format!("memory-cancel-{key}")), None, Some(t("取消").into())).h(text_px(28.)).on_click(self.on(Cmd::Memory(Do::Cancel), cx)))
                        .child(ui::primary_button(SharedString::from(format!("memory-save-{key}")), t("保存")).h(text_px(28.)).on_click(self.on(Cmd::Memory(Do::Save), cx))))
                    .into_any_element();
            }
            // Where it came from: the conversation it was said in, which a click opens there; or the hand that typed it.
            let library = memory.origin.as_ref().and_then(|origin| self.libraries.iter().find(|info| info.id == origin.library && !self.settings.hides(&info.id)));
            let from: Option<AnyElement> = match (&memory.origin, library) {
                (Some(origin), Some(info)) => Some(
                    div()
                        .id(SharedString::from(format!("memory-from-{key}-{i}")))
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .text_color(Theme::accent())
                        .hover(|s| s.underline())
                        .on_click(self.on(Cmd::Memory(Do::Go(origin.clone())), cx))
                        .child(if info.draft { t("来自首页的一次对话").to_string() } else { tf!("来自「{}」的对话", "From a conversation in “{}”", info.name) })
                        .into_any_element(),
                ),
                (Some(_), None) => Some(div().child(t("来自一次已不在的对话")).into_any_element()),
                (None, _) => Some(div().child(t("手写")).into_any_element()),
            };
            let other = !memory.by.is_empty() && memory.by != self.settings.member;
            // Long unused: faded, at the end of its list (`memory::listed`); kept and on all the same.
            let stale = memory.stale(&now);
            let writing = div()
                .id(SharedString::from(format!("memory-writing-{key}-{i}")))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(3.))
                .cursor_pointer()
                .text_color(if memory.writing { Theme::accent() } else { Theme::text_tertiary() })
                .hover(|s| s.text_color(Theme::text_secondary()))
                .tooltip(ui::tip(t("开着时，写作里的润色、仿写、换个说法、译成…也照这一条做；人自己写的命令不带。")))
                .on_click(self.on(Cmd::Memory(Do::Writing(scope, memory.id.clone(), !memory.writing)), cx))
                .child(ui::icon(if memory.writing { "check" } else { "square" }, 11., if memory.writing { Theme::accent() } else { Theme::text_tertiary() }))
                .child(t("写作时也带上"));
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .w_full()
                .min_h(px(48.))
                .px(px(16.))
                .py(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(120.))
                        .gap(px(2.))
                        .child(div().when(memory.off || stale, |d| d.text_color(Theme::text_tertiary())).child(memory.text.clone()))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(text_px(12.))
                                .text_color(Theme::text_tertiary())
                                .children(from)
                                .child(div().flex_none().child(format!("· {}", wisp_core::time::date_text(&memory.created_at))))
                                .when(other, |d| d.child(div().flex_none().child(t("· 其他成员记下"))))
                                .when(stale, |d| d.child(div().flex_none().child(t("· 很久没用到")).id(SharedString::from(format!("memory-stale-{key}-{i}"))).tooltip(ui::tip(tf!("{} 天以上没有带给对话：不会自动停用或忘掉。", "Not given to a conversation for over {} days: it is not switched off or forgotten for it.", memory::STALE_DAYS)))))
                                .child(div().flex_none().child("·"))
                                .child(writing),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .child(ui::icon_action(SharedString::from(format!("memory-edit-{key}-{i}")), "pen-line", Theme::text_tertiary(), t("修改")).on_click(self.on(Cmd::Memory(Do::Edit(scope, memory.id.clone())), cx)))
                        .child(ui::icon_action(SharedString::from(format!("memory-forget-{key}-{i}")), "bin", Theme::text_tertiary(), t("忘掉")).on_click(self.on(Cmd::Memory(Do::Forget(scope, memory.id.clone())), cx)))
                        .child(div().pl(px(6.)).child(switch(SharedString::from(format!("memory-on-{key}-{i}")), !memory.off).tooltip(ui::tip(if memory.off { t("停用中：不带给助手") } else { t("开着：带给助手") })).on_click(self.on(Cmd::Memory(Do::Off(scope, memory.id.clone(), !memory.off)), cx)))),
                )
                .into_any_element()
        }).collect();
        if memories.is_empty() { rows.push(div().px(px(16.)).py(px(12.)).text_color(Theme::text_tertiary()).child(t("还没有记忆。")).into_any_element()) }
        rows.push(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .py(px(10.))
                .child(div().flex_1().min_w_0().child(ui::field(add, window, cx)))
                .child(crate::settings::button(SharedString::from(format!("memory-add-{key}")), t("添加")).on_click(self.on(Cmd::Memory(Do::Add(scope)), cx)))
                .into_any_element(),
        );
        rows
    }

    /// The line under the last answer of a conversation that was given memories: how many, opening to which, and the
    /// way to 设置 › 记忆. Of the context, so of every answer since it was built; said under the last only.
    pub(crate) fn render_remembered(&self, talk: Talk, chat: &crate::chat_state::Chat, cx: &mut Context<Self>) -> Option<AnyElement> {
        if chat.ctx.is_none() || chat.remembered.is_empty() { return None }
        let side = talk.side();
        let open = chat.remembered_open;
        let rows: Vec<AnyElement> = if open {
            chat.remembered.iter().enumerate().map(|(n, memory)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(text_px(20.))
                    .min_w_0()
                    .text_color(Theme::text_secondary())
                    .child(div().flex_none().text_color(Theme::accent()).child(if memory.scope == Scope::Me { t("关于我") } else { t("文献库") }))
                    .child(div().id(SharedString::from(format!("remembered-{side}-{n}"))).min_w_0().truncate().child(memory.text.clone()))
                    .into_any_element()
            }).collect()
        } else { vec![] };
        Some(div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .text_size(text_px(12.))
            .child(
                div()
                    .id(SharedString::from(format!("remembered-line-{side}")))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(text_px(22.))
                    .cursor_pointer()
                    .text_color(Theme::text_tertiary())
                    .hover(|s| s.text_color(Theme::text_secondary()))
                    .on_click(self.on(Cmd::Memory(Do::Shown(talk)), cx))
                    .child(div().flex_none().child(tn!("用了 {n} 条记忆", "Used {n}", chat.remembered.len(), "memory")))
                    .child(ui::icon(if open { "chevron-down" } else { "chevron-right" }, 12., Theme::text_tertiary())),
            )
            .when(open, |d| d.child(div().flex().flex_col().gap(px(3.)).pl(px(10.)).ml(px(3.)).border_l_1().border_color(Theme::line()).children(rows).child(
                div()
                    .id(SharedString::from(format!("remembered-manage-{side}")))
                    .cursor_pointer()
                    .text_color(Theme::accent())
                    .hover(|s| s.underline())
                    .on_click(self.on(Cmd::OpenSettings(SettingsPage::Memory), cx))
                    .child(t("在设置里管理记忆")),
            )))
            .into_any_element())
    }

    /// What the debug step `memory` stands for (`dev.rs`), on 设置 › 记忆 (`settings:memory`) or under an answer:
    /// `add;me;<words>` or `add;library;<words>` typed into a field and added, `edit;<scope>;<n>` (the n-th row from
    /// the top, from 0), `type;<words>` into the field being edited, `save`, `off;<scope>;<n>`, `forget;<scope>;<n>`,
    /// `keep` (the first keeping button of the card under a conversation: 记住, 替换这条记忆, 记进术语表, 记成这份稿件的要求 or 加进筛选标准), `shown` (the line under the
    /// library conversation's last answer opened), `writing;<scope>;<n>` (a row's 写作时也带上), `offerwriting` (the card's), `tidy` (整理),
    /// `take;<n>` / `leave;<n>` (the n-th proposal of 整理 taken or left) and `keepone;<n>;<i>` (the i-th memory of a contradiction kept).
    #[cfg(debug_assertions)]
    pub(crate) fn memory_step(&mut self, arg: &str, cx: &mut Context<Self>) -> Option<Cmd> {
        let parts: Vec<&str> = arg.split(';').collect();
        let scope = |at: usize| parts.get(at).and_then(|key| Scope::from_key(key)).unwrap_or_default();
        let nth = |this: &Self, scope: Scope| parts.get(2).and_then(|n| n.parse::<usize>().ok()).and_then(|n| this.memories_listed(scope).get(n)).map(|memory| memory.id.clone());
        match parts[0] {
            "add" => {
                let scope = scope(1);
                let fields = self.settings_view.as_ref().and_then(|view| view.memory.as_ref())?;
                let input = if scope == Scope::Me { fields.add_mine.clone() } else { fields.add_library.clone() };
                input.update(cx, |input, cx| input.set_text(parts.get(2).copied().unwrap_or_default(), cx));
                Some(Cmd::Memory(Do::Add(scope)))
            }
            "edit" => nth(self, scope(1)).map(|id| Cmd::Memory(Do::Edit(scope(1), id))),
            "type" => {
                let (_, _, input) = self.settings_view.as_ref().and_then(|view| view.memory.as_ref()).and_then(|fields| fields.editing.clone())?;
                input.update(cx, |input, cx| input.set_text(parts.get(1).copied().unwrap_or_default(), cx));
                None
            }
            "save" => Some(Cmd::Memory(Do::Save)),
            "off" => nth(self, scope(1)).map(|id| Cmd::Memory(Do::Off(scope(1), id.clone(), !self.memories_listed(scope(1)).iter().any(|memory| memory.id == id && memory.off)))),
            "forget" => nth(self, scope(1)).map(|id| Cmd::Memory(Do::Forget(scope(1), id))),
            "keep" => {
                let lib = self.lib.as_ref()?;
                let talk = [Talk::Library, Talk::Paper, Talk::Write].into_iter().find(|&talk| lib.chat(talk).offer.is_some())?;
                let (_, offer) = lib.chat(talk).offer.as_ref()?;
                let n = offer.actions.iter().position(|action| action.keeps())?;
                Some(Cmd::Offer(talk, Some(n)))
            }
            "shown" => Some(Cmd::Memory(Do::Shown(Talk::Library))),
            "writing" => nth(self, scope(1)).map(|id| Cmd::Memory(Do::Writing(scope(1), id.clone(), !self.memories_listed(scope(1)).iter().any(|memory| memory.id == id && memory.writing)))),
            // The switch 写作时也带上 under the card's first button that keeps a memory.
            "offerwriting" => {
                let lib = self.lib.as_ref()?;
                let talk = [Talk::Library, Talk::Paper, Talk::Write].into_iter().find(|&talk| lib.chat(talk).offer.is_some())?;
                let n = lib.chat(talk).offer.as_ref()?.1.actions.iter().position(|action| matches!(action.kind.as_str(), "remember" | "replace_memory"))?;
                Some(Cmd::Memory(Do::OfferWriting(talk, n)))
            }
            "tidy" => Some(Cmd::Memory(Do::Tidy(crate::tidy::Do::Start))),
            "take" | "leave" => parts.get(1).and_then(|n| n.parse().ok()).map(|n| Cmd::Memory(Do::Tidy(if parts[0] == "take" { crate::tidy::Do::Take(n) } else { crate::tidy::Do::Leave(n) }))),
            "keepone" => Some(Cmd::Memory(Do::Tidy(crate::tidy::Do::KeepOne(parts.get(1)?.parse().ok()?, parts.get(2)?.parse().ok()?)))),
            _ => None,
        }
    }
}

impl Workspace {
    /// What a button of the assistant's card adds to a home of its own, as it will read once pressed: the glossary's
    /// row, the requirement or the screening goal with the line at its end; for a memory replaced, the one it replaces
    /// and the sentence in its place. A memory, new or replacing, has the switch 写作时也带上 under it, which the
    /// assistant may have proposed on and the person sets before pressing. `n` is the button's place on the card.
    pub(crate) fn offer_preview(&self, talk: Talk, n: usize, action: &wisp_core::offer::Action, cx: &mut Context<Self>) -> Option<AnyElement> {
        let lib = self.lib.as_ref()?;
        let side = talk.side();
        let mut writing = || {
            div()
                .id(SharedString::from(format!("offer-{side}-writing-{n}")))
                .flex()
                .items_center()
                .gap(px(4.))
                .cursor_pointer()
                .text_size(text_px(12.))
                .text_color(if action.writing { Theme::text_secondary() } else { Theme::text_tertiary() })
                .hover(|s| s.text_color(Theme::text()))
                .tooltip(ui::tip(t("开着时，写作里的润色、仿写、换个说法、译成…也照这一条做；之后可以在「设置 › 记忆」里改。")))
                .on_click(self.on(Cmd::Memory(Do::OfferWriting(talk, n)), cx))
                .child(ui::icon(if action.writing { "check" } else { "square" }, 12., if action.writing { Theme::accent() } else { Theme::text_tertiary() }))
                .child(t("写作时也带上"))
                .into_any_element()
        };
        match action.kind.as_str() {
            "remember" => Some(writing()),
            "replace_memory" => {
                // The one replaced as the conversation was given it: what the assistant saw.
                let chat = lib.chat(talk);
                let given: Vec<Memory> = chat.remembered.iter().chain(&chat.remembered_later).cloned().collect();
                let said = match memory::same_words(&given, &action.other) {
                    Some(old) => replaced(SharedString::from(format!("offer-{side}-replace")), &old.text, &action.arg),
                    None => div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(tf!("没有找到要替换的「{}」：按下后记成新的一条。", "“{}” is not among the memories: pressed, it is kept as a new one.", action.other)).into_any_element(),
                };
                Some(div().flex().flex_col().w_full().gap(px(6.)).child(said).child(writing()).into_any_element())
            }
            "glossary_term" => {
                let language = lib.glossary_language();
                let known = lib.glossary.terms.iter().find(|term| term.zh == action.arg && term.language == language);
                let said = match known {
                    Some(term) if term.other == action.other => tf!("术语表里已经有这一行：{} ↔ {}", "The glossary has this row already: {} ↔ {}", action.arg, action.other),
                    Some(term) => tf!("术语表里「{}」现在是 {}，会改成 {}", "The glossary has “{}” as {}; it becomes {}", action.arg, term.other, action.other),
                    None => tf!("术语表里会多一行：{} ↔ {}", "The glossary gains a row: {} ↔ {}", action.arg, action.other),
                };
                Some(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(said).into_any_element())
            }
            "manuscript_requirement" => {
                let before = lib.writing.current().map(|manuscript| manuscript.requirement.clone())?;
                Some(added(SharedString::from(format!("offer-{side}-requirement")), t("加完之后，这份稿件的要求是："), &before, &action.arg))
            }
            "screening_criteria" => Some(added(SharedString::from(format!("offer-{side}-criteria")), t("加完之后，筛选目标是："), &lib.info.criteria, &action.arg)),
            _ => None,
        }
    }
}

/// A memory and the sentence that is to replace it: the old one struck through and quiet, the new in the text's colour.
fn replaced(id: SharedString, old: &str, new: &str) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_col()
        .w_full()
        .gap(px(2.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .border_1()
        .border_color(Theme::line())
        .bg(Theme::bg_body())
        .text_size(text_px(12.))
        .line_height(text_px(18.))
        .child(div().text_color(Theme::text_tertiary()).line_through().child(old.to_string()))
        .child(div().text_color(Theme::text()).font_weight(FontWeight::MEDIUM).child(new.to_string()))
        .into_any_element()
}

/// The most of a text kept before the line added to it is shown, in characters: its end, where the line goes.
const ADDED_BEFORE: usize = 240;

/// A text with a line added at its end, as it will read (`habit::with_line`): what it says now, quiet and cut to its
/// end when long, and the line in the text's colour.
pub(crate) fn added(id: SharedString, caption: &'static str, before: &str, line: &str) -> AnyElement {
    let before = before.trim();
    let count = before.chars().count();
    let shown = if count > ADDED_BEFORE { format!("…{}", before.chars().skip(count - ADDED_BEFORE).collect::<String>()) } else { before.to_string() };
    div()
        .id(id)
        .flex()
        .flex_col()
        .w_full()
        .gap(px(4.))
        .child(div().text_size(text_px(11.)).text_color(Theme::text_tertiary()).child(caption))
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .gap(px(2.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .border_1()
                .border_color(Theme::line())
                .bg(Theme::bg_body())
                .text_size(text_px(12.))
                .line_height(text_px(18.))
                .when(!shown.is_empty(), |d| d.child(div().text_color(Theme::text_tertiary()).child(shown)))
                .child(div().text_color(Theme::text()).font_weight(FontWeight::MEDIUM).child(line.trim().to_string())),
        )
        .into_any_element()
}
