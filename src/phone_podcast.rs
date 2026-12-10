//! 生成播客 from a phone (`docs/dev/mobile.md`, "播客 on the phone"): the podcast of a paper made on this computer, in
//! the background, as the window's 播客 makes one (the assistant's model writes the script, DeepSeek speaks it), but
//! never played here (`wisp_core::podcast::make`). It is kept as the paper's two attachments, as one heard whole at the
//! desk is, so that the phone lists it with `list_podcasts` and plays it as any other.
//!
//! What comes of it goes to the phone that asked while it is made (`started`, `progress` a turn spoken, then `done` or
//! `failed`), and to a phone that asks for the same paper again meanwhile (another screen, a relay changed): one podcast
//! of a paper is made at a time. When it ends, the paired phones are told as of a run (做完时提醒手机), whether or not
//! the window is in front: the person is at the phone. The library is read again where the window holds it.

use crate::app::Workspace;
use gpui::*;
use serde_json::json;
use std::sync::{Arc, Mutex, PoisonError};
use wisp_core::podcast::{self, Progress};
use wisp_core::remote;
use wisp_core::store::Store;
use wisp_net::remote::Reply;

/// How many podcasts the phones may have made at once: each holds the model and the speech service for minutes.
const MAKING_MOST: usize = 2;

/// A podcast being made for a phone: who hears of it, how far it came.
pub(crate) struct Making {
    library: String,
    paper: String,
    watchers: Vec<Reply>,
    progress: Progress,
}

/// What became of one: the sound's attachment and the script's, how long it sounds and the paper's title.
struct Kept {
    sound: String,
    script: String,
    seconds: f32,
    title: String,
}

impl Making {
    fn tell(&self, event: serde_json::Value) {
        for watcher in &self.watchers { watcher.event(event.clone()); }
    }
}

fn progress_event(progress: Progress) -> serde_json::Value {
    json!({"kind": "progress", "turns": progress.turns, "seconds": progress.seconds})
}

impl Workspace {
    /// A phone asks for the podcast of `paper` in `library`: it is made in the background unless it is already being
    /// made, in which case the phone hears of that one.
    pub(crate) fn phone_podcast(&mut self, library: String, paper: String, reply: Reply, cx: &mut Context<Self>) {
        let Some(info) = self.libraries.iter().find(|info| !info.draft && (info.id == library || info.name == library)).cloned() else { return reply_refused(&reply, remote::NOT_FOUND, "电脑上没有这个文献库：它可能已经被移除了。") };
        if let Some(making) = self.phones.podcasts.iter().find(|making| { let making = lock(making); making.library == info.id && making.paper == paper }) {
            let mut making = lock(making);
            reply.event(json!({"kind": "started", "again": true}));
            if making.progress.turns > 0 { reply.event(progress_event(making.progress)); }
            making.watchers.push(reply);
            return;
        }
        if self.phones.podcasts.len() >= MAKING_MOST { return reply_refused(&reply, remote::BUSY, "电脑正在为手机生成另外两期播客：等它们做好再要这一期。") }
        let Some(provider) = self.settings.speech_provider().cloned().filter(|provider| !provider.key().is_empty()) else {
            return reply_refused(&reply, remote::REFUSED, "电脑上还没有配置语音服务：播客的声音来自 DeepSeek 的语音服务，按字数计费。在电脑上的「设置 › AI › 模型」添加 DeepSeek 并填上它的 API Key，就能生成了。");
        };
        let profile = self.settings.speaking_profile_for(wisp_core::settings::Task::Chat);
        if let Some(missing) = profile.missing() { return reply_refused(&reply, remote::REFUSED, &format!("电脑上写播客稿的模型{missing}：在电脑上的「设置 › AI」里补上。")) }
        let language = match self.settings.language { wisp_core::settings::Language::Zh => "中文", wisp_core::settings::Language::En => "英文" };
        let english = crate::i18n::is_english();
        let making = Arc::new(Mutex::new(Making { library: info.id.clone(), paper: paper.clone(), watchers: vec![reply], progress: Progress::default() }));
        lock(&making).tell(json!({"kind": "started"}));
        self.phones.podcasts.push(making.clone());
        let (dir, heard) = (info.dir.clone(), making.clone());
        let (base, key, proxy) = (provider.base_url.clone(), provider.key(), provider.proxy.clone());
        let paper_id = paper.clone();
        let work = move || -> Result<Kept, String> {
            let mut store = Store::open(&dir).map_err(|e| format!("{e:#}"))?;
            let found = store.get_paper(&paper_id).map_err(|_| "这个文献库里没有这篇文献：它可能已经被移除了。".to_string())?;
            // The text of its full text, else of its first PDF; a paper with neither is talked over from its record.
            let files = store.paper_files(&paper_id).map_err(|e| format!("{e:#}"))?;
            let pdf = files.iter().filter(|file| file.format == "pdf").min_by_key(|file| file.kind != "fulltext");
            let kept = pdf.and_then(|file| match store.fulltext_pages(&file.id) { Ok(Some(Ok(pages))) => Some(pages), _ => None });
            let pages = crate::listening::pages_of(kept, pdf.map(|file| store.file_path(file))).unwrap_or_default();
            let request = podcast::request(&profile, language, &found, &pages)?;
            let (sender, events) = async_channel::unbounded();
            let protocol = profile.protocol;
            std::thread::Builder::new().name("podcast-script".into()).spawn(move || wisp_net::stream_chat(request, protocol, sender)).map_err(|error| error.to_string())?;
            let speak = |voice: &str, text: &str, take: &mut dyn FnMut(&[u8])| {
                let request = wisp_core::speech::request(&base, &key, &proxy, voice, text)?;
                wisp_net::speak(&request, |bytes| { take(bytes); true })
            };
            let made = podcast::make(|| events.recv_blocking().ok(), speak, |progress| {
                let mut making = lock(&heard);
                making.progress = progress;
                making.tell(progress_event(progress));
            })?;
            let seconds = wisp_core::speech::seconds(made.pcm.len() / 2);
            let name = podcast::file_name(&found.title, english);
            let temp = std::env::temp_dir().join(format!("wisp-phone-podcast-{}", wisp_core::remote::new_id()));
            let (audio, text) = (temp.join(format!("{name}.wav")), temp.join(format!("{name}.md")));
            let written = std::fs::create_dir_all(&temp).and_then(|_| std::fs::write(&audio, podcast::wav(&made.pcm))).and_then(|_| std::fs::write(&text, podcast::transcript(&found.title, &made.turns, english)));
            let kept = written.map_err(|e| e.to_string()).and_then(|_| {
                let sound = store.import_file(&paper_id, &audio, "other").map_err(|e| format!("{e:#}"))?;
                let script = store.import_file(&paper_id, &text, "other").map_err(|e| format!("{e:#}"))?;
                Ok(Kept { sound: sound.id, script: script.id, seconds, title: found.title.clone() })
            });
            let _ = std::fs::remove_dir_all(&temp);
            kept.map_err(|why| format!("播客做好了，却没有存下来：{why}"))
        };
        let title = self.paper_title(&info.id, &paper);
        self.say(tf!("手机上要了「{}」的播客：在后台生成，不在电脑上播放，做好后存为这篇的附件。", "The phone asked for a podcast of “{}”: it is made in the background, not played here, and kept with the paper.", title), cx);
        let library_name = info.name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx.background_executor().spawn(async move { work() }).await;
            this.update(cx, |this, cx| this.phone_podcast_ended(&making, &library_name, result, cx)).ok();
        })
        .detach();
    }

    /// A podcast made for a phone ended: its watchers told, the library read again where the window holds it, every
    /// paired phone told.
    fn phone_podcast_ended(&mut self, making: &Arc<Mutex<Making>>, library_name: &str, result: Result<Kept, String>, cx: &mut Context<Self>) {
        self.phones.podcasts.retain(|other| !Arc::ptr_eq(other, making));
        let making = lock(making);
        let (library, paper) = (making.library.clone(), making.paper.clone());
        let title = match &result { Ok(kept) => kept.title.clone(), Err(_) => self.paper_title(&library, &paper) };
        let said = match &result {
            Ok(kept) => {
                making.tell(json!({"kind": "done", "sound": kept.sound, "script": kept.script, "seconds": kept.seconds}));
                tf!("「{}」的播客做好了（{} 分钟），已存为这篇的附件", "The podcast of “{}” is ready ({} min), kept with the paper", title, (kept.seconds / 60.).ceil() as u32)
            }
            Err(why) => {
                making.tell(json!({"kind": "failed", "message": why}));
                tf!("「{}」的播客没有做成：{}", "The podcast of “{}” was not made: {}", title, crate::i18n::reasons(why))
            }
        };
        drop(making);
        if result.is_ok() { self.in_library(&library, cx, |this, cx| { this.change(cx, |_| Ok(())); }); }
        if result.is_ok() { self.say(said.clone(), cx) } else { self.fail(said.clone(), cx) }
        if !self.settings.phone_quiet && let Some(desk) = self.phones.desk() {
            desk.notify(&remote::notice(&remote::Notice { library, library_name: library_name.to_string(), what: remote::Noticed::Run, conversation: String::new(), paper, said: said.to_string(), error: result.is_err() }));
        }
        cx.notify();
    }

    /// The title of a paper of a library the window holds, else a word for it.
    fn paper_title(&self, library: &str, paper: &str) -> String {
        let held = self.lib.iter().chain(self.parked.iter()).find(|lib| lib.info.id == library).and_then(|lib| lib.paper(paper)).map(|paper| paper.title.clone());
        held.or_else(|| {
            let info = self.libraries.iter().find(|info| info.id == library)?;
            Store::open(&info.dir).ok()?.get_paper(paper).ok().map(|paper| paper.title)
        })
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| crate::i18n::t("这篇文献").to_string())
    }
}

fn lock(making: &Mutex<Making>) -> std::sync::MutexGuard<'_, Making> {
    making.lock().unwrap_or_else(PoisonError::into_inner)
}

fn reply_refused(reply: &Reply, code: &str, sentence: &str) {
    reply.error(code, sentence);
}
