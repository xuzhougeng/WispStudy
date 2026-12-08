//! 手机 (设置 › 手机, `docs/dev/mobile.md`): the window's side of a phone. The link (`wisp_net::remote::Desk`) runs here
//! while 手机连接 is on and a phone is paired or a pairing waits, answers out of the data folder the window is on, and
//! tells the window what is its own over a channel (`Heard`): a phone that said hello is written into
//! `Settings::phones`, one that unpaired is taken out, a question for the assistant is answered here (`phone_asked`).
//!
//! 配对新手机 is a dialog (`Modal::Pair`) with the pairing's link as a QR code. The pairing waiting in it is held here
//! only, never in the settings: it is written there with the phone's first hello, and the dialog closed before that (or
//! the app quit) withdraws it, so a code photographed off the screen is worth nothing once the dialog is gone.
//!
//! Until the owner runs a relay at `remote::RELAY` and the iOS app is in the App Store, the page is listed only when
//! `WISP_STUDY_PHONE` is set (`offered`), and nothing of this runs otherwise.

use crate::app::{Cmd, Workspace};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::modal::Modal;
use crate::settings::{button, field_of, group, note, row, row_said, switch};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::*;
use std::sync::Arc;
use std::time::Duration;
use wisp_core::remote::{self, Device, Link, Phone};
use wisp_core::settings::Settings;
use wisp_core::time;
use wisp_net::relay::Backoff;
use wisp_net::remote::{Config, Desk, Heard, Reply};

/// What a phone's question is answered with until the window's assistant takes them (step 4 of `docs/dev/mobile.md`).
/// In Chinese, as every sentence of the protocol is: the phone shows it as it comes.
pub const NO_ASKING: &str = "这个版本的 Wisp Study 还不能回答从手机上问的问题：请在电脑上问，或者等电脑上的应用更新。";
/// How often the relay is asked whether it is still there while the page is on show and it was.
const STILL_THERE: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// 手机连接 turned on or off.
    Toggle,
    /// 配对新手机: a new pairing, shown as a QR code.
    Pair,
    /// The pairing's link onto the clipboard.
    CopyLink,
    /// 取消配对 asked: the confirmation, for the phone of this secret.
    AskUnpair(String),
    /// 取消配对 confirmed.
    Unpair(String),
}

/// Whether the relay of new pairings answers, as last asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Reach {
    #[default]
    Unknown,
    Asking,
    There,
    Away(String),
}

/// The pairing 配对新手机 shows, waiting for its phone's first hello.
pub(crate) struct Waiting {
    pub(crate) link: Link,
    pub(crate) phone: Phone,
    pub(crate) code: Arc<Code>,
}

/// The modules of a QR code, row by row, dark ones `true`.
pub(crate) struct Code {
    pub(crate) width: usize,
    pub(crate) dark: Vec<bool>,
}

impl Code {
    pub(crate) fn of(text: &str) -> Option<Code> {
        let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
        Some(Code { width: code.width(), dark: code.to_colors().into_iter().map(|color| color == qrcode::Color::Dark).collect() })
    }

    /// The dark runs of row `y`, as (first column, how many).
    fn runs(&self, y: usize) -> Vec<(usize, usize)> {
        let mut runs = vec![];
        let row = &self.dark[y * self.width..(y + 1) * self.width];
        let mut x = 0;
        while x < self.width {
            if !row[x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < self.width && row[x] { x += 1 }
            runs.push((start, x - start));
        }
        runs
    }
}

/// The modules a scanner needs clear around a code on each side.
pub(crate) const QUIET: usize = 4;

/// The window's phones while it runs.
#[derive(Default)]
pub(crate) struct Phones {
    desk: Option<Desk>,
    /// Counts the desks started: what an earlier one still says, while its threads end, is not listened to.
    run: usize,
    pub(crate) waiting: Option<Waiting>,
    /// 中转服务器's field, made when the page is first opened.
    relay: Option<Entity<TextInput>>,
    _typed: Option<Subscription>,
    pub(crate) reach: Reach,
    /// Counts the askings of the relay begun: a later one ends the earlier.
    asked: usize,
    /// Counts what was typed into 中转服务器: what was typed is taken once the typing paused.
    typed: usize,
}

impl Phones {
    /// The data folder is another one now.
    pub(crate) fn follow(&self, root: &std::path::Path) {
        if let Some(desk) = &self.desk { desk.set_root(root) }
    }
}

// ---- what is decided without a window

/// Whether 设置 › 手机 is listed and anything of it runs: a relay of the owner's is named in `remote::RELAY`, or
/// `WISP_STUDY_PHONE` asks for the page (to try it against a relay of one's own).
pub fn offered() -> bool {
    offered_with(remote::RELAY, wisp_core::settings::env("PHONE").is_some_and(|value| !value.trim().is_empty()))
}

fn offered_with(relay: &str, asked: bool) -> bool {
    asked || !relay_placeholder(relay)
}

/// Whether `relay` is the address that stands for none (`.invalid` is nobody's name).
fn relay_placeholder(relay: &str) -> bool {
    host_of(relay).is_some_and(|host| host == "invalid" || host.ends_with(".invalid"))
}

/// The host of an `http(s)://` address, lower-cased, without its port.
fn host_of(address: &str) -> Option<String> {
    let rest = address.trim().strip_prefix("https://").or_else(|| address.trim().strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = if let Some(bracketed) = authority.strip_prefix('[') { bracketed.split(']').next()? } else { authority.split(':').next()? };
    (!host.is_empty()).then(|| host.to_lowercase())
}

/// The relay a new pairing goes through: the one typed, else `remote::RELAY`.
pub fn relay_of(settings: &Settings) -> String {
    let typed = settings.phone_relay.trim().trim_end_matches('/');
    if typed.is_empty() { remote::RELAY.to_string() } else { typed.to_string() }
}

/// What is wrong with a relay's address, as a key for `t`: it is `https://`, or `http://` on this computer or the local
/// network (the frames are sealed either way; the token the relay is shown is not). Empty is the default.
pub fn relay_problem(typed: &str) -> Option<&'static str> {
    let typed = typed.trim();
    if typed.is_empty() { return None }
    let Some(host) = host_of(typed) else { return Some("请填 https:// 开头的地址。") };
    if typed.starts_with("https://") || nearby(&host) { None } else { Some("http:// 只能用于这台电脑或局域网里的中转服务器，其他请用 https://。") }
}

/// A host on this computer or the local network.
fn nearby(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".local") || host.ends_with(".localhost") { return true }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

/// The phones that said hello: those 设置 › 手机 lists and the link answers. A pairing of another program's that never
/// had its hello (`remote_desk` on the same folder) is neither.
pub fn paired(phones: &[Phone]) -> Vec<&Phone> {
    phones.iter().filter(|phone| !phone.device.is_empty()).collect()
}

/// Whether the link is to run: the page offered, 手机连接 on, and a phone to answer.
pub fn runs(offered: bool, settings: &Settings, waiting: bool) -> bool {
    offered && settings.phone_on && (waiting || !paired(&settings.phones).is_empty())
}

/// What a phone's hello did to the settings.
#[derive(Debug, PartialEq)]
pub enum Hello {
    /// The pairing on show had its first hello: the phone, by its name, is now among the paired.
    Paired(String),
    /// A phone paired before: its name and when it was seen are written anew.
    Again,
    /// A pairing the settings no longer hold (unpaired meanwhile).
    Unknown,
}

/// A hello of the pairing `secret` at `now`: the phone named and seen, and a waiting pairing made one of `phones`.
pub fn hello(phones: &mut Vec<Phone>, waiting: Option<&Phone>, secret: &str, device: &Device, now: &str) -> Hello {
    if let Some(phone) = phones.iter_mut().find(|phone| phone.secret == secret) {
        if phone.device.is_empty() { phone.device = device.id.clone() }
        if !device.name.trim().is_empty() { phone.name = device.name.trim().to_string() }
        if let Some(platform) = device.platform() { phone.platform = platform.to_string() }
        phone.seen_at = now.to_string();
        return Hello::Again;
    }
    let Some(waiting) = waiting.filter(|phone| phone.secret == secret) else { return Hello::Unknown };
    let name = device.name.trim().to_string();
    phones.push(Phone { device: device.id.clone(), name: name.clone(), platform: device.platform().unwrap_or_default().to_string(), seen_at: now.to_string(), ..waiting.clone() });
    Hello::Paired(name)
}

/// A phone as the window calls it: by the name it gave, or 手机 when it gave none (the settings keep what it said).
fn named(name: &str) -> String {
    if name.trim().is_empty() { t("手机").to_string() } else { name.trim().to_string() }
}

/// What a phone said it is, in the words people know it by; nothing for a platform not known or not said.
fn platform_word(platform: &str) -> Option<&'static str> {
    match platform {
        "ios" => Some("iPhone"),
        "android" => Some("Android"),
        _ => None,
    }
}

/// The phone `secret` asked something at `now`; whether the settings changed.
pub fn seen(phones: &mut [Phone], secret: &str, now: &str) -> bool {
    let Some(phone) = phones.iter_mut().find(|phone| phone.secret == secret) else { return false };
    phone.seen_at = now.to_string();
    true
}

/// The phone `secret` taken out of the settings.
pub fn forget(phones: &mut Vec<Phone>, secret: &str) -> Option<Phone> {
    let at = phones.iter().position(|phone| phone.secret == secret)?;
    Some(phones.remove(at))
}

/// How long the pairing made at `paired_at` still waits for its phone at `now` (milliseconds since the epoch); zero
/// once it lapsed.
pub fn left(paired_at: &str, now: i64) -> Duration {
    let at = time::millis(paired_at);
    if at == 0 { return Duration::ZERO }
    Duration::from_millis((remote::PAIRING_SECS * 1000 - (now - at)).max(0) as u64)
}

/// When a phone was last seen, as 历史 and the bell say times: today's and yesterday's by the clock, others by the date.
fn when(at: &str) -> String {
    match time::ago_today(at) {
        time::Ago::Today | time::Ago::Yesterday if time::millis(at) > 0 => format!("{} {}", t(time::ago_today(at).label()), time::clock_time(at)),
        _ => time::short_time(at),
    }
}

/// The computer's name, as the phone will call it: the one the system shows (macOS's 电脑名称), else the host's.
fn computer_name() -> String {
    static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        if let Ok(output) = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output() {
            let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if output.status.success() && !name.is_empty() { return name }
        }
        for key in ["COMPUTERNAME", "HOSTNAME"] {
            if let Ok(name) = std::env::var(key) && !name.trim().is_empty() { return name.trim().to_string() }
        }
        "Wisp Study".to_string()
    });
    NAME.clone()
}

/// The room of a pairing let go deleted on the relay, on a thread of its own: nothing waits for it.
fn delete_room(phone: &Phone) {
    let Some(keys) = phone.keys() else { return };
    let relay = phone.relay.clone();
    std::thread::spawn(move || {
        if let Ok(client) = wisp_net::relay::Client::new(&relay, &keys.room, &keys.token) { let _ = client.delete(); }
    });
}

impl Workspace {
    pub(crate) fn run_phones(&mut self, what: Do, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            Do::Toggle => {
                self.settings.phone_on = !self.settings.phone_on;
                self.save_settings(cx);
                // Off: what waits is let go without a word to the relay, and nothing is sent from now on.
                if !self.settings.phone_on && let Some(waiting) = self.phones.waiting.take() {
                    if let Some(desk) = &self.phones.desk { desk.leave(&waiting.phone.secret) }
                    if matches!(self.modal, Some(Modal::Pair)) { self.run(Cmd::CloseModal, window, cx) }
                }
                self.phones_tend(cx);
                self.phones_ask_relay(cx);
            }
            Do::Pair => self.pair_phone(cx),
            Do::CopyLink => {
                let Some(waiting) = &self.phones.waiting else { return };
                cx.write_to_clipboard(ClipboardItem::new_string(waiting.link.url()));
                self.say(t("已复制配对链接。它和二维码一样，只能配对一台手机。"), cx);
            }
            Do::AskUnpair(secret) => {
                let Some(phone) = self.settings.phones.iter().find(|phone| phone.secret == secret) else { return };
                let name = named(&phone.name);
                let message = if self.phones.desk.is_some() {
                    t("手机上的这次配对会随之失效，以后要用得重新扫码。手机会在下次连接时得知。").to_string()
                } else {
                    t("手机上的这次配对会随之失效，以后要用得重新扫码。手机连接现在关着，手机得不到通知，只会发现电脑不再回答。").to_string()
                };
                self.modal = Some(Modal::Confirm { title: tf!("取消与「{name}」的配对？", "Unpair “{name}”?"), message, action: t("取消配对").into(), cmd: Cmd::Phone(Do::Unpair(secret)) });
            }
            Do::Unpair(secret) => {
                if let Some(desk) = &self.phones.desk { desk.unpair(&secret) }
                if let Some(phone) = forget(&mut self.settings.phones, &secret) {
                    self.save_settings(cx);
                    self.say(tf!("已取消与「{}」的配对。", "Unpaired “{}”.", named(&phone.name)), cx);
                }
                self.phones_tend(cx);
                self.run(Cmd::CloseModal, window, cx);
            }
        }
        cx.notify();
    }

    /// The link started, kept or stopped as the settings and the dialog now ask (`runs`), and every phone to answer
    /// handed to it: at the app's start, and after anything that changes what it answers.
    pub(crate) fn phones_tend(&mut self, cx: &mut Context<Self>) {
        if !runs(offered(), &self.settings, self.phones.waiting.is_some()) {
            // Dropped, the desk stops every pairing: nothing more is answered or sent.
            self.phones.desk = None;
            return;
        }
        if self.phones.desk.is_none() {
            let (desk, hear) = Desk::start(Config { root: self.root.clone(), name: computer_name(), app: env!("CARGO_PKG_VERSION").into(), around: Arc::new(crate::nap::awake) });
            self.phones.run += 1;
            let run = self.phones.run;
            cx.spawn(async move |this, cx| {
                while let Ok(heard) = hear.recv().await {
                    if this.update(cx, |this, cx| if this.phones.run == run && this.phones.desk.is_some() { this.phone_heard(heard, cx) }).is_err() { break }
                }
            })
            .detach();
            self.phones.desk = Some(desk);
        }
        let Some(desk) = &self.phones.desk else { return };
        let mut failed = None;
        for phone in paired(&self.settings.phones).into_iter().chain(self.phones.waiting.as_ref().map(|waiting| &waiting.phone)) {
            if let Err(why) = desk.pair(phone) { failed = Some(why) }
        }
        if let Some(why) = failed { self.fail(tf!("有一台手机连不上：{}", "A phone cannot be reached: {}", crate::i18n::phrase(&why)), cx) }
    }

    /// The proxy changed: the pairings go on through the new one (a pairing's way to the relay is made when it starts).
    pub(crate) fn phones_proxy_changed(&mut self, cx: &mut Context<Self>) {
        if self.phones.desk.take().is_some() { self.phones_tend(cx) }
        self.phones_ask_relay(cx);
    }

    fn phone_heard(&mut self, heard: Heard, cx: &mut Context<Self>) {
        match heard {
            Heard::Hello { secret, device, .. } => match hello(&mut self.settings.phones, self.phones.waiting.as_ref().map(|waiting| &waiting.phone), &secret, &device, &time::now_iso()) {
                Hello::Paired(name) => {
                    let name = named(&name);
                    self.phones.waiting = None;
                    if matches!(self.modal, Some(Modal::Pair)) {
                        self.modal = None;
                        self.modal_subscriptions.clear();
                    }
                    self.save_settings(cx);
                    self.say(tf!("已和「{name}」配对。", "Paired with “{name}”."), cx);
                }
                Hello::Again => self.save_settings(cx),
                Hello::Unknown => {}
            },
            Heard::Seen { secret } => {
                if seen(&mut self.settings.phones, &secret, &time::now_iso()) { self.save_settings(cx) }
            }
            Heard::Ask { secret, ask, reply } => self.phone_asked(&secret, ask, reply, cx),
            // Nothing is answering here that a stop could end (step 4 ends the question it names).
            Heard::Stop { .. } => {}
            Heard::Unpaired { secret } => {
                if let Some(phone) = forget(&mut self.settings.phones, &secret) {
                    self.save_settings(cx);
                    self.say(tf!("「{}」在手机上取消了配对。", "“{}” was unpaired on the phone.", named(&phone.name)), cx);
                }
                self.phones_tend(cx);
            }
            Heard::Expired { secret } => {
                if self.phones.waiting.as_ref().is_some_and(|waiting| waiting.phone.secret == secret) { self.pairing_lapsed(cx) }
            }
        }
        cx.notify();
    }

    /// A question from the phone `secret` for the assistant. This version answers none: the phone is told so. Step 4
    /// runs it here in the window's assistant (`docs/dev/mobile.md`, "Asking"), with `ask` (the library, the paper or
    /// none, the conversation to go on with or none, the text) and `reply` to send its events back through.
    fn phone_asked(&mut self, _secret: &str, _ask: remote::Ask, reply: Reply, _cx: &mut Context<Self>) {
        reply.error(remote::REFUSED, NO_ASKING);
    }

    // ---- 配对新手机

    fn pair_phone(&mut self, cx: &mut Context<Self>) {
        if !self.settings.phone_on { return }
        let relay = relay_of(&self.settings);
        if let Some(problem) = relay_problem(&self.settings.phone_relay) { return self.fail(t(problem), cx) }
        self.pairing_withdraw();
        let link = match Link::new(&relay, &computer_name()) {
            Ok(link) => link,
            Err(why) => return self.fail(why, cx),
        };
        let Some(code) = Code::of(&link.url()) else { return self.fail(t("配对链接太长，画不成二维码。"), cx) };
        let phone = Phone::waiting(&link);
        let (secret, paired_at) = (phone.secret.clone(), phone.paired_at.clone());
        self.phones.waiting = Some(Waiting { link, phone, code: Arc::new(code) });
        self.modal_subscriptions.clear();
        self.modal_error.clear();
        self.modal = Some(Modal::Pair);
        self.phones_tend(cx);
        // The pairing lapses with the time it gives, whether or not the desk's thread said so by then.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(left(&paired_at, time::now_millis())).await;
            this.update(cx, |this, cx| {
                if this.phones.waiting.as_ref().is_some_and(|waiting| waiting.phone.secret == secret) { this.pairing_lapsed(cx) }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The pairing on show waited its ten minutes: let go, and the dialog closed with a word on why.
    fn pairing_lapsed(&mut self, cx: &mut Context<Self>) {
        self.pairing_withdraw();
        if matches!(self.modal, Some(Modal::Pair)) {
            self.modal = None;
            self.modal_subscriptions.clear();
        }
        self.say(t("配对二维码已过期。要配对，请再点一次「配对新手机」。"), cx);
        self.phones_tend(cx);
    }

    /// The pairing waiting let go: not answered from now on, and its room deleted on the relay.
    fn pairing_withdraw(&mut self) {
        let Some(waiting) = self.phones.waiting.take() else { return };
        if let Some(desk) = &self.phones.desk { desk.leave(&waiting.phone.secret) }
        if self.settings.phone_on { delete_room(&waiting.phone) }
    }

    /// The dialog of a pairing gone by any way but its phone's hello (closed, replaced by another, the window gone to
    /// another page): the pairing goes with it. Asked as the dialogs are drawn.
    pub(crate) fn tend_pairing(&mut self, cx: &mut Context<Self>) {
        if self.phones.waiting.is_none() || matches!(self.modal, Some(Modal::Pair)) { return }
        self.pairing_withdraw();
        self.phones_tend(cx);
    }

    // ---- the relay

    /// Ask, while 设置 › 手机 is on show and 手机连接 is on, whether the relay of new pairings answers: again half a minute
    /// after it did, and after a wait that doubles to a minute (`Backoff`) while it does not. A later asking ends this.
    pub(crate) fn phones_ask_relay(&mut self, cx: &mut Context<Self>) {
        self.phones.asked += 1;
        let asked = self.phones.asked;
        let on_show = move |this: &Workspace| this.settings.phone_on && this.phones.asked == asked && this.settings_view.as_ref().is_some_and(|view| view.page == crate::settings::SettingsPage::Phone);
        if !on_show(self) {
            self.phones.reach = Reach::Unknown;
            return;
        }
        let relay = relay_of(&self.settings);
        if relay_problem(&self.settings.phone_relay).is_some() || relay_placeholder(&relay) {
            self.phones.reach = Reach::Unknown;
            return;
        }
        self.phones.reach = Reach::Asking;
        cx.spawn(async move |this, cx| {
            let mut backoff = Backoff::default();
            loop {
                let to = relay.clone();
                let said = cx.background_executor().spawn(async move { wisp_net::relay::greet(&to) }).await;
                let Ok(going) = this.update(cx, |this, cx| {
                    if !on_show(this) { return false }
                    this.phones.reach = match said.clone() {
                        Ok(()) => Reach::There,
                        Err(why) => Reach::Away(why),
                    };
                    cx.notify();
                    true
                }) else { return };
                if !going { return }
                let wait = if said.is_ok() {
                    backoff.reset();
                    STILL_THERE
                } else {
                    backoff.wait()
                };
                cx.background_executor().timer(wait).await;
            }
        })
        .detach();
    }

    /// 中转服务器 as typed: kept once it is an address that can be one, and asked about.
    fn phone_relay_typed(&mut self, cx: &mut Context<Self>) {
        let Some(input) = &self.phones.relay else { return };
        let typed = input.read(cx).text().trim().trim_end_matches('/').to_string();
        cx.notify();
        if relay_problem(&typed).is_some() || typed == self.settings.phone_relay { return }
        self.settings.phone_relay = typed;
        self.save_settings(cx);
        self.phones_ask_relay(cx);
    }

    /// 设置 › 手机 opened: its field made the first time, and the relay asked about.
    pub(crate) fn phones_page_opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phones.relay.is_none() {
            let input = cx.new(|cx| TextInput::new(remote::RELAY, cx).with_text(&self.settings.phone_relay));
            // Asked once the typing paused: an address on its way passes through others.
            let typed = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| {
                if *event != InputEvent::Changed { return }
                this.phones.typed += 1;
                let typed = this.phones.typed;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(600)).await;
                    this.update(cx, |this, cx| if this.phones.typed == typed { this.phone_relay_typed(cx) }).ok();
                })
                .detach();
            });
            (self.phones.relay, self.phones._typed) = (Some(input), Some(typed));
        }
        self.phones_ask_relay(cx);
    }

    /// `phone:relay=<url>` (`dev.rs`): typed into 中转服务器, and taken at once.
    #[cfg(debug_assertions)]
    pub(crate) fn dev_phone_relay(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.phones.relay.clone() { input.update(cx, |input, cx| input.set_text(url, cx)) }
        if relay_problem(url).is_some() { return }
        self.settings.phone_relay = url.trim().trim_end_matches('/').to_string();
        self.save_settings(cx);
        self.phones_ask_relay(cx);
    }

    /// The link of the pairing on show (`phone:pair=<file>`).
    #[cfg(debug_assertions)]
    pub(crate) fn pairing_link(&self) -> Option<String> {
        self.phones.waiting.as_ref().map(|waiting| waiting.link.url())
    }

    // ---- drawing

    pub(crate) fn phone_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.settings.phone_on;
        let typed = self.phones.relay.as_ref().map(|input| input.read(cx).text().trim().to_string()).unwrap_or_default();
        let problem = relay_problem(&typed);
        let relay = relay_of(&self.settings);
        let said: (SharedString, Hsla) = if let Some(problem) = problem {
            (t(problem).into(), Theme::danger())
        } else if relay_placeholder(&relay) {
            (t("还没有默认的中转服务器：请填你自己运行的 wisp relay 的地址。").into(), Theme::danger())
        } else if !on {
            (t("手机连接关着，不会连接中转服务器。").into(), Theme::text_tertiary())
        } else {
            match &self.phones.reach {
                Reach::Unknown | Reach::Asking => (t("正在连接…").into(), Theme::text_tertiary()),
                Reach::There => (t("连得上。").into(), Theme::success()),
                Reach::Away(why) => {
                    // The network's sentences end with or without their stop: one is put after each.
                    let why = crate::i18n::reasons(why);
                    (tf!("连不上：{}。过一会儿会再试。", "Cannot reach it: {}. It will be tried again in a while.", why.trim_end_matches(['。', '.'])).into(), Theme::danger())
                }
            }
        };
        let field = match &self.phones.relay {
            Some(input) => field_of(input, 280., problem.is_some(), window, cx),
            None => div(),
        };
        let link = group(None, vec![
            row(t("手机连接"), Some(t("打开后，配对过的手机可以通过中转服务器查看这台电脑上的文献库。关着的时候，什么都不会发出去。").into()), switch("phone-on", on).on_click(self.on(Cmd::Phone(Do::Toggle), cx))).into_any_element(),
            row_said(t("中转服务器"), Some(said), field).into_any_element(),
        ]);
        let mut rows: Vec<AnyElement> = paired(&self.settings.phones)
            .into_iter()
            .enumerate()
            .map(|(i, phone)| {
                let seen = if phone.seen_at.is_empty() { t("还没有用过").to_string() } else { tf!("最近使用：{}", "Last used: {}", when(&phone.seen_at)) };
                // What it is beside when it was used, quieter than its name: a phone that did not say is only a phone.
                let seen = match platform_word(&phone.platform) {
                    Some(word) => format!("{word} · {seen}"),
                    None => seen,
                };
                row(named(&phone.name), Some(seen.into()), button(("phone-unpair", i), t("取消配对")).on_click(self.on(Cmd::Phone(Do::AskUnpair(phone.secret.clone())), cx))).into_any_element()
            })
            .collect();
        let pair = if on {
            button("phone-pair", t("配对…")).on_click(self.on(Cmd::Phone(Do::Pair), cx))
        } else {
            button("phone-pair", t("配对…")).opacity(0.5).cursor_default()
        };
        rows.push(row(t("配对新手机"), Some(if on { t("用手机上的 Wisp Study 扫一个二维码。") } else { t("先打开手机连接。") }.into()), pair).into_any_element());
        div()
            .flex()
            .flex_col()
            .w(px(self.column_width(window)))
            .gap(px(24.))
            .child(link)
            .child(group(Some(t("配对")), rows))
            .child(note(t("手机上看到的都来自这台电脑：电脑要开着、没有睡眠，并且打开着 Wisp Study，手机才连得上。")))
            .into_any_element()
    }

    /// 配对新手机: the code, the link, what a phone may do and what the relay sees.
    pub(crate) fn render_pair_dialog(&self, cx: &mut Context<Self>) -> Option<Div> {
        let waiting = self.phones.waiting.as_ref()?;
        let code = waiting.code.clone();
        let cells = code.width + 2 * QUIET;
        let module = (264 / cells).max(3) as f32;
        let side = module * cells as f32;
        let drawn = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin + point(px(module * QUIET as f32), px(module * QUIET as f32));
                for y in 0..code.width {
                    for (x, run) in code.runs(y) {
                        window.paint_quad(fill(Bounds::new(origin + point(px(module * x as f32), px(module * y as f32)), size(px(module * run as f32), px(module))), Theme::code_ink()));
                    }
                }
            },
        )
        .size(px(side));
        // A code is dark on light in either appearance: that is what a scanner reads.
        let code = div().flex().justify_center().child(div().flex_none().size(px(side)).rounded(px(8.)).bg(Theme::code_ground()).border_1().border_color(Theme::line()).child(drawn));
        let url = waiting.link.url();
        let link = div()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(8.))
            .bg(Theme::bg_sunken())
            .child(div().flex_1().min_w_0().font_family(theme::MONO_FONT).text_size(text_px(11.)).line_height(text_px(16.)).text_color(Theme::text_secondary()).child(self.selectable("pair-link", url, cx)))
            .child(ui::ghost_button("pair-copy", Some("copy"), None).h(text_px(24.)).min_w(px(24.)).tooltip(ui::tip(t("复制配对链接"))).on_click(self.on(Cmd::Phone(Do::CopyLink), cx)));
        let line = |text: &'static str| div().text_color(Theme::text_secondary()).line_height(text_px(20.)).child(t(text));
        Some(
            ui::dialog(440.)
                .child(ui::dialog_title(t("配对新手机")))
                .child(
                    div()
                        .id("modal-body")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .gap(px(12.))
                        .px(px(20.))
                        .py(px(8.))
                        .child(line("在手机上打开 Wisp Study，扫这个二维码。"))
                        .child(code)
                        // What decides whether to go on comes before the link, which is for a phone without a camera:
                        // at a large interface font the link takes six lines.
                        .child(line("配对后，这台手机可以查看这台电脑上的文献库、读 PDF 和以前的对话，不能改动任何东西。"))
                        .child(line("手机和电脑之间的内容都经过加密，中转服务器只负责转交，读不到。"))
                        .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("二维码 10 分钟内有效，只能配对一台手机；关掉这个窗口，它就作废。没有相机（比如模拟器）时，复制下面的链接粘贴过去。")))
                        .child(link),
                )
                .child(div().flex().flex_none().justify_end().px(px(20.)).py(px(14.)).child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Code, Hello, QUIET, forget, hello, left, offered_with, paired, platform_word, relay_of, relay_problem, runs, seen};
    use std::time::Duration;
    use wisp_core::remote::{self, Device, Link, Phone};
    use wisp_core::settings::Settings;

    fn phone(secret: &str, device: &str) -> Phone {
        Phone { device: device.into(), name: format!("phone {secret}"), secret: secret.into(), relay: "https://relay.example.org".into(), paired_at: "2026-12-08T10:00:00Z".into(), seen_at: String::new(), platform: String::new() }
    }

    #[test]
    fn the_page_is_offered_with_a_real_relay_or_when_asked() {
        assert!(!offered_with("https://relay.example.invalid", false));
        assert!(!offered_with("https://relay.example.invalid/", false));
        assert!(offered_with("https://relay.example.invalid", true));
        assert!(offered_with("https://relay.wisp.study", false));
        // The placeholder this build has stays one until the owner names the relay: the page is not shown by itself.
        assert!(!offered_with(remote::RELAY, false));
    }

    #[test]
    fn a_relay_is_https_or_nearby() {
        assert_eq!(relay_problem(""), None);
        assert_eq!(relay_problem("https://relay.example.org"), None);
        for nearby in ["http://127.0.0.1:4879", "http://localhost:4879/", "http://[::1]:4879", "http://192.168.1.20:4879", "http://10.0.0.2", "http://mac-mini.local:4879"] { assert_eq!(relay_problem(nearby), None, "{nearby}") }
        assert!(relay_problem("http://relay.example.org").is_some());
        assert!(relay_problem("http://8.8.8.8").is_some());
        assert!(relay_problem("relay.example.org").is_some());
        assert!(relay_problem("ftp://relay.example.org").is_some());
        let mut settings = Settings::default();
        assert_eq!(relay_of(&settings), remote::RELAY);
        settings.phone_relay = " http://127.0.0.1:4879/ ".into();
        assert_eq!(relay_of(&settings), "http://127.0.0.1:4879");
    }

    #[test]
    fn the_link_runs_while_on_with_a_phone_to_answer() {
        let mut settings = Settings::default();
        // A pairing that never had its hello (of `remote_desk`, on the same folder) is not listed, nor answered.
        settings.phones = vec![phone("a", ""), phone("b", "device-b")];
        assert_eq!(paired(&settings.phones).iter().map(|p| p.secret.as_str()).collect::<Vec<_>>(), ["b"]);
        assert!(!runs(true, &settings, false), "off");
        settings.phone_on = true;
        assert!(runs(true, &settings, false));
        assert!(!runs(false, &settings, true), "not offered");
        settings.phones.retain(|p| p.device.is_empty());
        assert!(!runs(true, &settings, false), "nobody to answer");
        assert!(runs(true, &settings, true), "a pairing on show");
    }

    #[test]
    fn a_hello_pairs_the_waiting_and_names_the_known() {
        let link = Link::new("http://127.0.0.1:4879", "desk").unwrap();
        let waiting = Phone::waiting(&link);
        let mut phones = vec![phone("b", "device-b")];
        let device = Device { id: "device-new".into(), name: " 书房的手机 ".into(), app: "1.0".into(), platform: "android".into() };
        // Not the one waiting, not one held: nothing.
        assert_eq!(hello(&mut phones, Some(&waiting), "other", &device, "2026-12-08T11:00:00Z"), Hello::Unknown);
        assert_eq!(phones.len(), 1);
        assert_eq!(hello(&mut phones, Some(&waiting), &waiting.secret, &device, "2026-12-08T11:00:00Z"), Hello::Paired("书房的手机".into()));
        let paired = phones.iter().find(|p| p.secret == waiting.secret).unwrap();
        assert_eq!((paired.device.as_str(), paired.name.as_str(), paired.platform.as_str(), paired.relay.as_str(), paired.seen_at.as_str()), ("device-new", "书房的手机", "android", "http://127.0.0.1:4879", "2026-12-08T11:00:00Z"));
        assert_eq!(paired.paired_at, waiting.paired_at);
        // Again, with another name and no platform said: the name and the time are new, the device and the platform stay.
        let renamed = Device { name: "旅行的手机".into(), platform: String::new(), ..device.clone() };
        assert_eq!(hello(&mut phones, None, &waiting.secret, &renamed, "2026-12-08T12:00:00Z"), Hello::Again);
        let again = phones.iter().find(|p| p.secret == waiting.secret).unwrap();
        assert_eq!((again.name.as_str(), again.seen_at.as_str(), again.device.as_str(), again.platform.as_str()), ("旅行的手机", "2026-12-08T12:00:00Z", "device-new", "android"));
        // A phone with no name keeps none (the window calls it 手机), and a platform not known is not kept.
        let mut fresh = vec![];
        let nameless = Device { id: "x".into(), platform: "harmony".into(), ..Default::default() };
        assert_eq!(hello(&mut fresh, Some(&waiting), &waiting.secret, &nameless, "2026-12-08T11:00:00Z"), Hello::Paired(String::new()));
        assert_eq!((fresh[0].name.as_str(), fresh[0].platform.as_str()), ("", ""));
        assert_eq!((platform_word("ios"), platform_word("android"), platform_word("")), (Some("iPhone"), Some("Android"), None));
        assert!(seen(&mut phones, "b", "2026-12-08T13:00:00Z"));
        assert!(!seen(&mut phones, "gone", "2026-12-08T13:00:00Z"));
        assert_eq!(forget(&mut phones, "b").map(|p| p.secret), Some("b".into()));
        assert_eq!(forget(&mut phones, "b"), None);
        assert_eq!(phones.len(), 1);
    }

    #[test]
    fn a_pairing_lapses_after_ten_minutes() {
        let at = wisp_core::time::millis;
        assert_eq!(left("2026-12-08T10:00:00Z", at("2026-12-08T10:00:00Z")), Duration::from_secs(remote::PAIRING_SECS as u64));
        assert_eq!(left("2026-12-08T10:00:00Z", at("2026-12-08T10:09:30Z")), Duration::from_secs(30));
        assert_eq!(left("2026-12-08T10:00:00Z", at("2026-12-08T10:10:00Z")), Duration::ZERO);
        assert_eq!(left("2026-12-08T10:00:00Z", at("2026-12-08T11:00:00Z")), Duration::ZERO);
        assert_eq!(left("not a time", at("2026-12-08T10:00:00Z")), Duration::ZERO);
    }

    #[test]
    fn a_code_holds_the_link_in_runs() {
        let link = Link::new("https://relay.example.org", "一台电脑").unwrap().url();
        let code = Code::of(&link).unwrap();
        assert_eq!(code.dark.len(), code.width * code.width);
        // The finder pattern of the top-left corner: a run of seven, then the ring's two ends.
        assert_eq!(code.runs(0).first(), Some(&(0, 7)));
        assert_eq!(code.runs(1)[..2], [(0, 1), (6, 1)]);
        // What the dialog draws fits in it at three pixels a module at the least.
        assert!((code.width + 2 * QUIET) * 3 <= 264, "{} modules", code.width);
    }
}
