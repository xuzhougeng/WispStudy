//! 手机 (设置 › 手机, `docs/dev/mobile.md`): the window's side of a phone. The link (`wisp_net::remote::Desk`) runs here
//! while 手机连接 is on and a phone is paired or a pairing waits, answers out of the data folder the window is on, and
//! tells the window what is its own over a channel (`Heard`): a phone that said hello is written into
//! `Settings::phones`, one that unpaired is taken out, a question for the assistant is answered here (`phone_asked`).
//!
//! A phone's question is the window's assistant answering in a conversation of the library like any other, set aside
//! from the one on show (`Library::aside`), in a library loaded for the background when it is not open (`parked`). What
//! comes of it is sent to the phone as it comes (`phone_follow`, called where the conversation's answer moves on).
//!
//! 本机网络 (step 5): while the link runs and the switch is on, the window runs a relay of its own on the local network
//! (`wisp_net::relay::start_own`, opening only the rooms of the desk's pairings), named in new pairing links (`near`, or
//! as the only relay when there is no far one) and in every `hello` (`Desk::set_near`). It starts and stops with the
//! desk, whose pairings it lets in.
//!
//! 做完时提醒手机: what the home page's bell would say (an answer, a run done, a conversation waiting for a yes) is told
//! to every paired phone when it happens while the window is not in front (`reminding`, `remind_phones`), in the
//! library on show as well as in those left at work: `in_library` sees both. The note waits on the relay for a phone
//! not looking (`remote::notice`, `Desk::notify`).
//!
//! 配对新手机 is a dialog (`Modal::Pair`) with the pairing's link as a QR code. The pairing waiting in it is held here
//! only, never in the settings: it is written there with the phone's first hello, and the dialog closed before that (or
//! the app quit) withdraws it, so a code photographed off the screen is worth nothing once the dialog is gone.
//!
//! The page is listed always. 手机连接 is off until the person turns it on, and off nothing of this runs: nothing is
//! sent anywhere and no port is opened. With no far relay (`remote::RELAY` still the placeholder) 本机网络 is the way a
//! phone reaches the computer, and a pairing is offered only once there is a way (`ways`).

use crate::app::{Cmd, Talk, Workspace};
use crate::bell::{Done, Spot};
use crate::chat_state::{Chat, ChatImage, ChatItem, ChatQuote, PreparedCall};
use crate::i18n::t;
use crate::input::{InputEvent, TextInput};
use crate::modal::Modal;
use crate::settings::{button, field_of, group, note, row, row_lines, row_said, switch};
use crate::theme::{self, Theme, text_px};
use crate::ui;
use gpui::{prelude::FluentBuilder, *};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wisp_core::ai::Scope;
use wisp_core::remote::{self, Device, Link, Phone};
use wisp_core::settings::Settings;
use wisp_core::time;
use wisp_net::relay::{Backoff, Greet};
use wisp_net::remote::{Config, Desk, Heard, Reply};

/// The result a tool that waits for a yes gets in a phone's question, and what the model reads of it: nobody can give it
/// there. In Chinese, as every sentence of the protocol is.
pub const NOT_FROM_PHONE: &str = "这个问题是从手机上问的，那里不能同意这一步；回到电脑上可以接着这次对话做。";
/// The text of an answer goes to the phone a frame at most this often (`docs/dev/mobile.md`, "Events of an `ask`").
const TEXT_EVERY: Duration = Duration::from_millis(150);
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
    /// 本机网络 turned on or off.
    Near,
    /// 怎样得到一个中转: the two ways of running a relay of one's own, side by side.
    RelayHow,
    /// 使用: the relay and key typed, checked, and taken once they work.
    UseRelay,
    /// 做完时提醒手机 turned on or off.
    Remind,
}

/// Whether the relay of new pairings answers, as last asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Reach {
    #[default]
    Unknown,
    Asking,
    There,
    Away(Greet),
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
    /// How many PDFs wait for each phone, by its secret, and the signature kept here with its picture
    /// (`phone_files_read`).
    pub(crate) queued: HashMap<String, usize>,
    pub(crate) ink: Option<(wisp_core::annotpdf::Signature, Arc<RenderImage>)>,
    desk: Option<Desk>,
    /// Counts the desks started: what an earlier one still says, while its threads end, is not listened to.
    run: usize,
    pub(crate) waiting: Option<Waiting>,
    /// 中转服务器's field and its key's, made when the page is first opened. What is typed is taken only by 使用.
    relay: Option<Entity<TextInput>>,
    relay_key: Option<Entity<TextInput>>,
    _typed: Vec<Subscription>,
    pub(crate) reach: Reach,
    /// Counts the askings of the relay begun: a later one ends the earlier.
    asked: usize,
    /// 使用 pressed and its check not back yet.
    trying: bool,
    /// What the last 使用 found wrong, for the address and key it was pressed with.
    tried: Option<Tried>,
    /// The question each phone (by its secret) has being answered: one at a time.
    asking: HashMap<String, Asking>,
    /// 本机网络's relay while it runs, and why it did not start when it did not.
    near: Option<Near>,
    near_failed: Option<String>,
    /// The podcasts being made for phones (生成播客, `phone_podcast.rs`).
    pub(crate) podcasts: Vec<Arc<std::sync::Mutex<crate::phone_podcast::Making>>>,
}

/// A relay and key 使用 was pressed with, and why they were not taken.
struct Tried {
    relay: String,
    key: String,
    why: Greet,
}

/// The computer's own relay on the local network, and the address a phone reaches it at. Dropped, it stops.
struct Near {
    url: String,
    /// The same by the computer's address on the network when `url` is by its `.local` name (macOS), for Android
    /// phones, which look up no such name (`wisp_net::relay::near_by_address`). Asked again for each pairing link.
    address: Option<String>,
    _running: wisp_net::relay::Running,
}

/// Where a phone's question is being answered: the `ask`'s id, the library, and the conversation's place and key (`in_chat`).
#[derive(Clone, Debug)]
struct Asking {
    ask: String,
    library: String,
    talk: Talk,
    key: u64,
}

/// A phone's question as its conversation carries it (`Chat::phone`): what was sent to the phone so far.
pub(crate) struct Asked {
    secret: String,
    reply: Reply,
    library: String,
    key: u64,
    /// The question's place among the conversation's messages: what comes after it is its answer.
    at: usize,
    showing: remote::Showing,
    /// When text was last sent, and whether a send held back by `TEXT_EVERY` is on its way.
    sent: Option<Instant>,
    due: bool,
    /// The calls of its answer by their line's place: the call's id and the tool's name (`phone_tools`).
    calls: HashMap<usize, (String, String)>,
    /// The lines refused by themselves for want of a yes.
    refused: HashSet<usize>,
    /// The state last sent of each line.
    told: HashMap<usize, &'static str>,
    /// `done` or `failed` was sent: nothing more is.
    ended: bool,
    /// The passages the phone quoted (引用给助手), for `send_question` to write before the question as it writes those
    /// quoted at the desk.
    quotes: Vec<ChatQuote>,
}

impl Asked {
    /// The passages quoted with the question, taken once.
    pub(crate) fn take_quotes(&mut self) -> Vec<ChatQuote> {
        std::mem::take(&mut self.quotes)
    }
}

/// The answer to the question at `at`, as the phone is sent it: its pieces (the text between tool calls) one after another.
fn answer_after(messages: &[ChatItem], at: usize) -> String {
    let mut text = String::new();
    for item in messages.iter().skip(at + 1) {
        let ChatItem::Answer(piece) = item else { continue };
        if piece.is_empty() { continue }
        if !text.is_empty() { text.push_str("\n\n") }
        text.push_str(piece);
    }
    text
}

/// The state of a tool's line as the phone is told it.
fn line_state(result: &Option<(String, bool)>, refused: bool) -> &'static str {
    match result {
        _ if refused => "refused",
        None => "running",
        Some((_, true)) => "failed",
        Some((_, false)) => "done",
    }
}

/// A turn's calls in a phone's question, before they are run (`run_tools`): each is noted for the phone by its line, and
/// one that would wait for a yes, or for a save dialog to say where its file goes, is refused by itself with
/// `NOT_FROM_PHONE`. Nothing for a conversation no phone asked in.
pub(crate) fn phone_tools(chat: &mut Chat, calls: &mut [PreparedCall], first: usize) {
    let Some(asked) = chat.phone.as_mut().filter(|asked| !asked.ended) else { return };
    for (n, call) in calls.iter_mut().enumerate() {
        asked.calls.insert(first + n, (call.id.clone(), call.name.clone()));
        let dialog = crate::chat_run::PLACED.contains(&call.name.as_str()) && call.outside.is_none() && call.args.is_ok();
        if chat.permissions.asks(call) || dialog {
            call.args = Err(NOT_FROM_PHONE.into());
            call.confirm = false;
            asked.refused.insert(first + n);
        }
    }
}

impl Phones {
    /// The link while it runs.
    pub(crate) fn desk(&self) -> Option<&Desk> {
        self.desk.as_ref()
    }

    /// The data folder is another one now.
    pub(crate) fn follow(&self, root: &std::path::Path) {
        if let Some(desk) = &self.desk { desk.set_root(root) }
    }
}

// ---- what is decided without a window

/// The ways a phone can reach this computer for a new pairing, as the settings say: a far relay (中转服务器 as typed,
/// else `remote::RELAY` once it is a real address) and 本机网络.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ways {
    pub far: bool,
    pub near: bool,
}

pub fn ways(settings: &Settings) -> Ways {
    Ways { far: relay_problem(&settings.phone_relay).is_none() && !relay_placeholder(&relay_of(settings)), near: settings.phone_near }
}

/// What 手机连接 says under its name, as a key for `t`, and whether it is something to do: switched on with no way for
/// a phone to reach the computer, what to turn on.
pub fn link_said(settings: &Settings) -> (&'static str, bool) {
    let ways = ways(settings);
    if settings.phone_on && !ways.far && !ways.near { return ("手机还连不到这台电脑：打开下面的本机网络（手机和电脑连着同一个网络时用），或者填一个中转服务器。", true) }
    ("打开后，配对过的手机可以查看这台电脑上的文献库，也可以向这里的助手提问。关着的时候，什么都不会发出去，也不会打开任何端口。", false)
}

/// Whether 配对新手机 is offered, or what it waits for, as a key for `t`: 手机连接 on, and a way for the phone to come.
pub fn pairing_offered(settings: &Settings) -> Result<(), &'static str> {
    let ways = ways(settings);
    if !settings.phone_on { return Err("先打开手机连接。") }
    if !ways.far && !ways.near { return Err("先打开本机网络，或者填一个中转服务器。") }
    Ok(())
}

/// A pairing heard on the far relay `relay` kept there from now on, with `key` when that is the relay used now
/// (`far`); whether anything changed.
pub fn moved(phones: &mut [Phone], secret: &str, relay: &str, far: &str, key: &str) -> bool {
    let Some(phone) = phones.iter_mut().find(|phone| phone.secret == secret) else { return false };
    if phone.relay.trim_end_matches('/') == relay { return false }
    phone.relay = relay.to_string();
    phone.relay_key = if relay == far { key.to_string() } else { String::new() };
    true
}

/// How a paired phone's way to the computer differs from the one a new pairing takes, as a key for `t`; nothing when it
/// does not. A pairing goes on through the relay it was paired through (`Phone::relay`) until the phone, told of the
/// far relay set later by `hello`, is heard there (`Heard::Moved`): it moves the next time it reaches the computer.
pub fn route_said(phone: &Phone, settings: &Settings) -> Option<&'static str> {
    if !ways(settings).far || phone.relay.trim_end_matches('/') == relay_of(settings) { return None }
    Some(if own_relay(&phone.relay) {
        "只走本机网络，下次在本机网络里连上时换上中转"
    } else if phone.near.is_empty() {
        "还走配对时的中转服务器，下次连上时换到新的"
    } else {
        "还走配对时的中转服务器，在家里也走本机网络；下次连上时换到新的"
    })
}

/// Where the phone apps are had, those set: the iPhone's and the Android's, by the names people know them by (label
/// keys, translated where shown). An iPhone app had through TestFlight says it is in testing.
pub fn app_sources(ios: &str, android: &str) -> Vec<(&'static str, String)> {
    let iphone = if host_of(ios).is_some_and(|host| host == "testflight.apple.com") { "iPhone（测试版，经 TestFlight 安装）" } else { "iPhone" };
    [(iphone, ios), ("Android（APK 安装包）", android)].into_iter().filter(|(_, url)| !url.trim().is_empty()).map(|(name, url)| (name, url.trim().to_string())).collect()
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

/// What 中转服务器 says of a relay that cannot be used, by why: what to look at, not only that it failed.
fn greet_said(why: &Greet) -> (SharedString, Hsla) {
    let said: SharedString = match why {
        // The network's sentences end with or without their stop: one is put after each.
        Greet::Unreached(why) => tf!("连不上：{}。过一会儿会再试。", "Cannot reach it: {}. It will be tried again in a while.", crate::i18n::reasons(why).trim_end_matches(['。', '.'])).into(),
        // Reached, and not what it should be.
        Greet::NotRelay(status) => tf!("那里有东西在答话（HTTP {}），但不是 Wisp Study 的中转服务器：看看地址是不是填对了。", "Something answers there (HTTP {}), but not a Wisp Study relay: check the address.", status).into(),
        Greet::Version(version) if *version > u64::from(wisp_core::relay::VERSION) => tf!("那里是更新版本的中转服务器（协议第 {} 版），这个版本的 Wisp Study 用不了它：请更新 Wisp Study。", "That is a relay of a newer version (protocol {}), which this version of Wisp Study cannot use: update Wisp Study.", version).into(),
        Greet::Version(version) => tf!("那里是旧版本的中转服务器（协议第 {} 版），用不了：请更新那里的 wisp relay 或 Worker。", "That is a relay of an older version (protocol {}), which cannot be used: update the wisp relay or Worker there.", version).into(),
        Greet::KeyWanted => t("这个中转服务器设了密钥：把它的密钥填在下面。").into(),
        Greet::KeyRefused(_) => t("中转服务器没有接受这个密钥：看看是不是和运行它时设的一样。").into(),
    };
    (said, Theme::danger())
}

/// The paired phones that go through `relay` (a far one), and how many of them also know the computer's own relay
/// (本机网络): what changing the relay leaves behind, and of those, which still reach the computer at home.
pub fn paired_through(phones: &[Phone], relay: &str) -> (usize, usize) {
    let through: Vec<&Phone> = paired(phones).into_iter().filter(|phone| !relay.is_empty() && phone.relay.trim_end_matches('/') == relay.trim_end_matches('/') && !own_relay(&phone.relay)).collect();
    (through.len(), through.iter().filter(|phone| !phone.near.is_empty()).count())
}

/// Whether a pairing's relay is a computer's own on the local network (本机网络), which is at `remote::NEAR_PORT` always:
/// a phone paired through it alone reaches the computer only on that network. A far relay may be nearby too (a
/// `wisp relay` on the same network); its port tells it apart.
fn own_relay(relay: &str) -> bool {
    let Some(host) = host_of(relay) else { return false };
    let authority = relay.trim().split_once("://").map_or("", |(_, rest)| rest).split(['/', '?', '#']).next().unwrap_or_default();
    let port = authority.rsplit_once(':').filter(|(_, port)| !port.contains(']')).map(|(_, port)| port);
    nearby(&host) && port == Some(remote::NEAR_PORT.to_string().as_str())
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

/// Whether the link is to run: 手机连接 on, and a phone to answer.
pub fn runs(settings: &Settings, waiting: bool) -> bool {
    settings.phone_on && (waiting || !paired(&settings.phones).is_empty())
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
        phone.reading = device.reading;
        phone.seen_at = now.to_string();
        return Hello::Again;
    }
    let Some(waiting) = waiting.filter(|phone| phone.secret == secret) else { return Hello::Unknown };
    let name = device.name.trim().to_string();
    phones.push(Phone { device: device.id.clone(), name: name.clone(), platform: device.platform().unwrap_or_default().to_string(), reading: device.reading, seen_at: now.to_string(), ..waiting.clone() });
    Hello::Paired(name)
}

/// Keep identically named phones distinguishable in both the settings and the paper menu.
pub(crate) fn destination(phones: &[&Phone], index: usize) -> String {
    let name = named(&phones[index].name);
    if phones.iter().filter(|phone| named(&phone.name) == name).count() > 1 {
        format!("{name} ({})", index + 1)
    } else { name }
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
pub(crate) fn computer_name() -> String {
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

/// A phone's question answered with an error in place of events.
/// The relays a new pairing link names, `relay` and `near`: the far one with the computer's own beside it when that
/// runs, and the computer's own alone when there is no far one (`docs/dev/mobile.md`, "Two relays", 1). The
/// computer's own is `near` by `address` when it has one beside its `.local` name, which an Android phone cannot look
/// up: the link is read before the computer knows which phone read it. Alone, it is `relay` by its name, which stays
/// when the address changes, and `near` by its address.
fn link_relays(far: Option<&str>, near: Option<&str>, address: Option<&str>) -> Option<(String, String)> {
    match (far, near) {
        (Some(far), near) => Some((far.to_string(), address.or(near).unwrap_or_default().to_string())),
        (None, Some(near)) => Some((near.to_string(), address.unwrap_or_default().to_string())),
        (None, None) => None,
    }
}

/// The computer's own relay on all interfaces at `remote::NEAR_PORT`, letting in the desk's pairings, and the address a
/// phone on the local network reaches it at (`near_host`: the `.local` name, else the IP). The error is a sentence for
/// 设置 › 手机.
fn start_near(desk: &Desk) -> Result<Near, String> {
    let address = format!("0.0.0.0:{}", remote::NEAR_PORT);
    // Tried first on its own so a port taken is told apart: the relay's listener says only that it could not listen.
    if let Err(err) = std::net::TcpListener::bind(&address) {
        return Err(if err.kind() == std::io::ErrorKind::AddrInUse {
            tf!("端口 {} 已经被别的程序占用（也许是另一个 Wisp Study 或 wisp relay）。关掉它，再把本机网络关上重开。", "Port {} is taken by another program (another Wisp Study or wisp relay, perhaps). Quit it, then turn Local network off and on again.", remote::NEAR_PORT)
        } else {
            tf!("开不起来：{}", "It could not start: {}", err)
        });
    }
    let quiet: wisp_net::relay::Heard = Arc::new(|_: &str, _: &str, _: u16| {});
    let running = wisp_net::relay::start_own(&address, desk.opens(), quiet).map_err(|why| tf!("开不起来：{}", "It could not start: {}", why))?;
    let url = format!("http://{}:{}", wisp_net::relay::near_host(), running.address().port());
    Ok(Near { address: wisp_net::relay::near_by_address(&url), url, _running: running })
}

fn refuse(reply: &Reply, code: &str, sentence: &str) {
    reply.error(code, sentence);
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
            Do::RelayHow => self.modal = Some(Modal::RelayHow),
            Do::Remind => {
                self.settings.phone_quiet = !self.settings.phone_quiet;
                self.save_settings(cx);
            }
            Do::UseRelay => self.phone_relay_use(cx),
            Do::Near => {
                self.settings.phone_near = !self.settings.phone_near;
                self.save_settings(cx);
                // A phone paired through this relay alone has no other way to the computer.
                let cut = self.phones.near.as_ref().filter(|_| !self.settings.phone_near).is_some_and(|near| paired(&self.settings.phones).iter().any(|phone| phone.relay == near.url));
                self.phones_tend(cx);
                if cut { self.say(t("本机网络关了：只通过它配对的手机现在连不上这台电脑。"), cx) }
            }
            Do::Unpair(secret) => {
                if let Some(desk) = &self.phones.desk { desk.unpair(&secret) }
                if let Some(phone) = forget(&mut self.settings.phones, &secret) {
                    if let Some(keys) = phone.keys() { let _ = wisp_core::delivery::forget(&self.root, &keys.room); }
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
        if !runs(&self.settings, self.phones.waiting.is_some()) {
            // Dropped, the desk stops every pairing: nothing more is answered or sent. Its own relay goes with it.
            (self.phones.near, self.phones.near_failed) = (None, None);
            self.phones.desk = None;
            return;
        }
        self.phones_desk(cx);
        // The far relay a new pairing goes through: every pairing is answered there too, and a phone paired another way
        // learns of it from `hello` and moves to it.
        if let Some(desk) = &self.phones.desk {
            let far = ways(&self.settings).far.then(|| relay_of(&self.settings));
            desk.set_far(far.as_deref().map(|far| (far, self.settings.phone_relay_key.as_str())));
        }
        self.phones_near();
        let Some(desk) = &self.phones.desk else { return };
        let mut failed = None;
        for phone in paired(&self.settings.phones).into_iter().chain(self.phones.waiting.as_ref().map(|waiting| &waiting.phone)) {
            if let Err(why) = desk.pair(phone) { failed = Some(why) }
        }
        if let Some(why) = failed { self.fail(tf!("有一台手机连不上：{}", "A phone cannot be reached: {}", crate::i18n::phrase(&why)), cx) }
    }

    /// The desk started, when it is not running, with what it hears taken to `phone_heard`.
    fn phones_desk(&mut self, cx: &mut Context<Self>) {
        if self.phones.desk.is_none() {
            // A relay of an earlier desk lets in that desk's pairings only.
            self.phones.near = None;
            let (desk, hear) = Desk::start(Config { root: self.root.clone(), name: computer_name(), app: env!("CARGO_PKG_VERSION").into(), around: Arc::new(crate::nap::awake) });
            self.phones.run += 1;
            let run = self.phones.run;
            // With the window: a library a phone asks about may have to be loaded (`build_library`).
            let main = self.main_window;
            cx.spawn(async move |this, cx| {
                while let Ok(heard) = hear.recv().await {
                    let Some(this) = this.upgrade() else { break };
                    let went = cx.update_window(main, |_, window, cx| this.update(cx, |this, cx| if this.phones.run == run && this.phones.desk.is_some() { this.phone_heard(heard, window, cx) }));
                    if went.is_err() { break }
                }
            })
            .detach();
            self.phones.desk = Some(desk);
        }
    }

    /// 本机网络's relay started or stopped as the switch says, while the desk runs, and the desk told where it is: every
    /// pairing is answered there too, and a phone learns of it from its next `hello`.
    fn phones_near(&mut self) {
        let Some(desk) = &self.phones.desk else { return };
        if !self.settings.phone_near {
            (self.phones.near, self.phones.near_failed) = (None, None);
        } else if self.phones.near.is_none() {
            match start_near(desk) {
                Ok(near) => (self.phones.near, self.phones.near_failed) = (Some(near), None),
                Err(why) => self.phones.near_failed = Some(why),
            }
        }
        desk.set_near(self.phones.near.as_ref().map(|near| near.url.as_str()));
    }

    /// The proxy changed: the pairings go on through the new one (a pairing's way to the relay is made when it starts).
    pub(crate) fn phones_proxy_changed(&mut self, cx: &mut Context<Self>) {
        if self.phones.desk.take().is_some() { self.phones_tend(cx) }
        self.phones_ask_relay(cx);
    }

    fn phone_heard(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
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
            Heard::Ask { secret, ask, reply } => self.phone_asked(&secret, ask, reply, window, cx),
            // The answer stops as 停止 stops it; it is told to the phone as one that ended (`phone_follow`).
            Heard::Stop { secret, ask } => {
                let Some(asking) = self.phones.asking.get(&secret).filter(|asking| asking.ask == ask).cloned() else { return };
                self.in_library(&asking.library, cx, |this, cx| this.in_chat(asking.talk, asking.key, cx, |this, cx| this.stop_chat(asking.talk, cx)));
            }
            Heard::Unpaired { secret } => {
                if let Some(phone) = forget(&mut self.settings.phones, &secret) {
                    if let Some(keys) = phone.keys() { let _ = wisp_core::delivery::forget(&self.root, &keys.room); }
                    self.save_settings(cx);
                    self.say(tf!("「{}」在手机上取消了配对。", "“{}” was unpaired on the phone.", named(&phone.name)), cx);
                }
                self.phones_tend(cx);
            }
            Heard::Received { .. } => self.phone_files_read(cx),
            Heard::Signature { secret } => {
                self.phone_files_read(cx);
                let name = self.settings.phones.iter().find(|phone| phone.secret == secret).map(|phone| named(&phone.name)).unwrap_or_else(|| t("手机").into());
                self.say_with(tf!("「{name}」发来了手写签名，可以签在 PDF 上了。", "“{name}” sent a signature. You can put it on a PDF."), t("打开「PDF」"), Cmd::PdfMode(crate::pdf_mode::Do::Open), cx);
            }
            Heard::Podcast { library, paper, reply, .. } => self.phone_podcast(library, paper, reply, cx),
            // The phone learnt of the far relay from `hello` and was heard there: the pairing is kept there, with its key.
            Heard::Moved { secret, relay } => {
                let (far, key) = (relay_of(&self.settings), self.settings.phone_relay_key.clone());
                if moved(&mut self.settings.phones, &secret, &relay, &far, &key) { self.save_settings(cx) }
            }
            // A phone added a paper: the library is read again where the window holds it, as one written from outside.
            Heard::Changed { library } => {
                self.in_library(&library, cx, |this, cx| { this.change(cx, |_| Ok(())); });
            }
            Heard::Expired { secret } => {
                if self.phones.waiting.as_ref().is_some_and(|waiting| waiting.phone.secret == secret) { self.pairing_lapsed(cx) }
            }
        }
        cx.notify();
    }

    /// A question from the phone `secret` for the assistant, answered by the window's in the library it names, which is
    /// loaded for the background when it is neither on show nor answering off screen, and let go when it is done.
    fn phone_asked(&mut self, secret: &str, ask: remote::Ask, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        // One at a time; one whose conversation is no longer anywhere (its library removed meanwhile) is not waited for.
        if let Some(asking) = self.phones.asking.get(secret) {
            if self.still_answering(asking) { return refuse(&reply, remote::BUSY, "这台手机上一个问题还没答完：等它答完，或者先停下它。") }
            self.phones.asking.remove(secret);
        }
        let Some(info) = self.libraries.iter().find(|info| !info.draft && (info.id == ask.library || info.name == ask.library)).cloned() else { return refuse(&reply, remote::NOT_FOUND, "电脑上没有这个文献库：它可能已经被移除了。") };
        let id = info.id.clone();
        if !self.lib.as_ref().is_some_and(|lib| lib.info.id == id) && !self.parked.iter().any(|lib| lib.info.id == id) {
            match self.build_library(info, window, cx) {
                // Among those answering off screen: `in_library` lets it go again if nothing comes to be at work in it.
                Ok(lib) => self.parked.push(lib),
                Err(why) => return refuse(&reply, remote::FAILED, &why),
            }
        }
        let secret = secret.to_string();
        self.in_library(&id, cx, |this, cx| this.phone_ask_here(secret, ask, reply, cx));
    }

    /// The question asked in the library in `lib`'s place (`in_library`): in a conversation of its own, never the one on show,
    /// unless the phone goes on with that very one. Its scope is what the phone names, not what the window shows.
    fn phone_ask_here(&mut self, secret: String, ask: remote::Ask, reply: Reply, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let (talk, scope, about, taken) = match &ask.conversation {
            Some(id) => {
                if lib.talks().any(|(_, chat)| chat.id == *id && chat.busy) { return refuse(&reply, remote::BUSY, "这次对话正在回答：等它答完再接着问。") }
                let conversation = match lib.store.conversation(id) {
                    Ok(Some(conversation)) => conversation,
                    Ok(None) => return refuse(&reply, remote::NOT_FOUND, "这次对话已经不在了。"),
                    Err(err) => return refuse(&reply, remote::FAILED, &format!("{err:#}")),
                };
                let papers: Vec<String> = conversation.paper_id.split('+').filter(|paper| !paper.is_empty()).map(str::to_string).collect();
                let scope = match papers.as_slice() {
                    [] => Scope::Library,
                    _ if papers.iter().any(|paper| lib.paper(paper).is_none()) => return refuse(&reply, remote::REFUSED, "手机上只能接着文献库和文献的对话问；写作里的对话回到电脑上接着。"),
                    [one] => Scope::Paper(one.clone()),
                    several => Scope::Papers(several.to_vec()),
                };
                let talk = if papers.is_empty() { Talk::Library } else { Talk::Paper };
                // An idle copy kept from before would be stale once the phone's answer is saved: the kept one is read instead.
                lib.left_talks.retain(|chat| chat.id != *id);
                (talk, scope, (!papers.is_empty()).then(|| conversation.paper_id.clone()), Some(conversation))
            }
            None => match &ask.paper {
                Some(paper) if lib.paper(paper).is_none() => return refuse(&reply, remote::NOT_FOUND, "这个文献库里没有这篇文献：它可能已经被移除了。"),
                Some(paper) => (Talk::Paper, Scope::Paper(paper.clone()), Some(paper.clone()), None),
                None => (Talk::Library, Scope::Library, None, None),
            },
        };
        // What came with the question: the passages quoted, each under its paper (the one asked about when it names none),
        // and the pieces of pages cut out, made pictures a model takes as one pasted at the desk is.
        let quoted = |quote: &remote::Quote| quote.paper.clone().or_else(|| ask.paper.clone()).or_else(|| match &scope { Scope::Paper(one) => Some(one.clone()), _ => None });
        let quotes: Vec<ChatQuote> = ask.quotes.iter().filter_map(|quote| Some(ChatQuote { paper_id: quoted(quote)?, file_id: quote.file.clone(), page: quote.page, last: quote.last, text: quote.text.clone() })).collect();
        let mut images = vec![];
        for picture in &ask.pictures {
            match crate::picture::prepare(picture.bytes.clone()) {
                Ok(image) => images.push(ChatImage { id: wisp_core::model::new_id("I"), image: Arc::new(image) }),
                Err(why) => return refuse(&reply, remote::REFUSED, &why),
            }
        }
        // A passage sent with no words asks what the desk asks of one sent so.
        let text = if ask.text.trim().is_empty() && !quotes.is_empty() { t("这段原文说了什么？在这篇文献里起什么作用？").to_string() } else { ask.text.clone() };
        // The one on show is gone on with where it is; any other is put in a place of its own for the question, and set aside after.
        let here = taken.as_ref().is_some_and(|conversation| lib.chat(talk).id == conversation.id);
        let mut held = Chat::new("", cx);
        let Some(lib) = self.lib.as_mut() else { return };
        if !here {
            std::mem::swap(lib.chat_mut(talk), &mut held);
            if let Some(conversation) = taken { crate::chat_run::fill_conversation(lib, talk, conversation) }
        }
        let library = lib.info.id.clone();
        let chat = lib.chat_mut(talk);
        let key = chat.key;
        chat.given = Some(scope);
        if !here { chat.about = about }
        chat.phone = Some(Asked { secret: secret.clone(), reply, library: library.clone(), key, at: chat.messages.len(), showing: Default::default(), sent: None, due: false, calls: HashMap::new(), refused: HashSet::new(), told: HashMap::new(), ended: false, quotes });
        let sent = self.send_question(talk, Some((text, images, vec![])), None, cx);
        let model = self.chat_profile(crate::mention::Place::Chat(talk)).model;
        let Some(lib) = self.lib.as_mut() else { return };
        let chat = lib.chat_mut(talk);
        let Some(asked) = chat.phone.take() else { return };
        if sent {
            asked.reply.event(json!({"kind": "started", "conversation": chat.id, "model": model}));
            chat.phone = Some(asked);
            self.phones.asking.insert(secret, Asking { ask: ask.id, library, talk, key });
        } else {
            let why = if chat.error.is_empty() { "这个问题没能发出去。".to_string() } else { chat.error.clone() };
            refuse(&asked.reply, remote::FAILED, &why);
        }
        if !here && let Some(lib) = self.lib.as_mut() {
            std::mem::swap(lib.chat_mut(talk), &mut held);
            if sent { lib.aside.push((talk, held)) }
        }
        cx.notify();
    }

    /// Whether the conversation a phone's question is answered in still answers, in the library on show or one off screen.
    fn still_answering(&self, asking: &Asking) -> bool {
        self.lib.iter().chain(self.parked.iter()).filter(|lib| lib.info.id == asking.library).any(|lib| lib.talks().any(|(_, chat)| chat.key == asking.key && chat.busy))
    }

    /// What came of a phone's question since it was last told, sent to it: the tools' lines as they begin and end, the
    /// text as `remote::Showing` gives it (a frame every `TEXT_EVERY` at most), and `done` or `failed` once the answer
    /// ended (`stopped` when it was stopped). Called where the answer of `talk`'s conversation moves on; nothing for a
    /// conversation no phone asked in.
    /// Whether what ends now is told to the phones: the link runs with a phone paired, 做完时提醒手机 is on, and the
    /// window is not in front (nobody is looking at it; when somebody is, the window says it itself).
    pub(crate) fn reminding(&self, cx: &App) -> bool {
        !self.settings.phone_quiet && self.phones.desk.is_some() && !paired(&self.settings.phones).is_empty() && cx.active_window().is_none()
    }

    /// Tell the paired phones of `rows`, as the bell has them. A conversation of the home page is of a library not on
    /// the shelf, which a phone cannot open: left out. One of 写作 is told as its library, which the phone opens.
    pub(crate) fn remind_phones(&self, rows: &[Done]) {
        let Some(desk) = &self.phones.desk else { return };
        for row in rows {
            if !self.libraries.iter().any(|info| info.id == row.library && !info.draft) { continue }
            let (what, conversation, paper) = match &row.spot {
                Spot::Run { paper, .. } => (remote::Noticed::Run, String::new(), paper.clone()),
                Spot::Bulletin { .. } => (remote::Noticed::Run, String::new(), String::new()),
                Spot::Answer { talk, chat, paper } => {
                    let what = if row.waits.is_some() { remote::Noticed::Waits } else { remote::Noticed::Answer };
                    (what, if *talk == Talk::Write { String::new() } else { chat.clone() }, paper.clone())
                }
            };
            let notice = remote::Notice { library: row.library.clone(), library_name: row.name.clone(), what, conversation, paper, said: row.said.clone(), error: row.error };
            desk.notify(&remote::notice(&notice));
        }
    }

    pub(crate) fn phone_follow(&mut self, talk: Talk, stopped: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.as_mut() else { return };
        let (store, own) = (&lib.store, lib.info.id.clone());
        let chat = chat_of!(lib, talk);
        let Some(mut asked) = chat.phone.take() else { return };
        if asked.ended { return chat.phone = Some(asked) }
        // The `S2` of a citation is the paper's second PDF, counted as the window counts them; of a paper in another library, none.
        let attachment = |library: &str, paper: &str, n: usize| (library == own).then(|| store.paper_files(paper).ok()).flatten()?.into_iter().filter(|file| file.kind != "fulltext" && file.format == "pdf").nth(n.checked_sub(1)?).map(|file| file.id);
        let sources = chat.sources().to_vec();
        let text = answer_after(&chat.messages, asked.at);
        let mut flushed = false;
        let mut lines = vec![];
        for (place, item) in chat.messages.iter().enumerate().skip(asked.at + 1) {
            let ChatItem::Tool { call, result, .. } = item else { continue };
            let state = line_state(result, asked.refused.contains(&place));
            if asked.told.get(&place) == Some(&state) { continue }
            asked.told.insert(place, state);
            let (id, name) = asked.calls.get(&place).cloned().unwrap_or_else(|| (place.to_string(), String::new()));
            lines.push(json!({"kind": "tool", "call": id, "name": name, "title": call, "state": state}));
        }
        // What was written before a tool began is the phone's before the tool's line.
        if !lines.is_empty() || !chat.busy || asked.sent.is_none_or(|sent| sent.elapsed() >= TEXT_EVERY) {
            let add = asked.showing.more(&text, &sources, &asked.library, &attachment);
            if !add.is_empty() {
                asked.reply.event(json!({"kind": "text", "add": add}));
                asked.sent = Some(Instant::now());
            }
            flushed = true;
        }
        for line in lines { asked.reply.event(line); }
        let mut ended = None;
        if !chat.busy {
            if chat.error.is_empty() {
                let shown = remote::shown(&text, &sources, &asked.library, &attachment);
                asked.reply.event(json!({"kind": "done", "conversation": chat.id, "stopped": stopped, "shown": shown}));
            } else {
                asked.reply.event(json!({"kind": "failed", "message": chat.error}));
            }
            asked.ended = true;
            ended = Some(asked.secret.clone());
        } else if !flushed && !asked.due {
            // Held back: sent once the time is up, whether or not more came by then.
            asked.due = true;
            let wait = TEXT_EVERY.saturating_sub(asked.sent.map_or(Duration::ZERO, |sent| sent.elapsed()));
            let (library, key) = (asked.library.clone(), asked.key);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |this, cx| this.in_library(&library, cx, |this, cx| this.in_chat(talk, key, cx, |this, cx| {
                    if let Some(asked) = this.lib.as_mut().and_then(|lib| lib.chat_mut(talk).phone.as_mut()) { asked.due = false }
                    this.phone_follow(talk, false, cx)
                }))).ok();
            })
            .detach();
        }
        chat.phone = Some(asked);
        if let Some(secret) = ended { self.phones.asking.remove(&secret); }
    }

    // ---- 配对新手机

    fn pair_phone(&mut self, cx: &mut Context<Self>) {
        if !self.settings.phone_on { return }
        let relay = relay_of(&self.settings);
        if let Some(problem) = relay_problem(&self.settings.phone_relay) { return self.fail(t(problem), cx) }
        if let Err(waits) = pairing_offered(&self.settings) { return self.fail(t(waits), cx) }
        let far = ways(&self.settings).far;
        self.pairing_withdraw();
        // 本机网络's relay runs before the link is made, which names it: with the desk, whose pairings it lets in.
        if self.settings.phone_near {
            self.phones_desk(cx);
            self.phones_near();
        }
        // The address may have changed since the relay started (another network): the link names the one now.
        if let Some(near) = &mut self.phones.near { near.address = wisp_net::relay::near_by_address(&near.url) }
        let near = self.phones.near.as_ref().map(|near| near.url.as_str());
        let address = self.phones.near.as_ref().and_then(|near| near.address.as_deref());
        let made = match link_relays(far.then_some(relay.as_str()), near, address) {
            Some((relay, near)) => Link::new(&relay, &computer_name()).map(|link| link.with_near(&near)),
            None => Err(self.phones.near_failed.clone().unwrap_or_else(|| t("本机网络没有开起来。").to_string())),
        };
        let link = match made {
            Ok(link) => link,
            Err(why) => {
                // The desk started for it stops again when it has nothing else to answer.
                self.phones_tend(cx);
                return self.fail(why, cx);
            }
        };
        let Some(code) = Code::of(&link.url()) else {
            self.phones_tend(cx);
            return self.fail(t("配对链接太长，画不成二维码。"), cx);
        };
        // The relay's key goes with the pairing made through it, for the computer alone: the link has none.
        let relay_key = if far && link.relay.trim_end_matches('/') == relay { self.settings.phone_relay_key.clone() } else { String::new() };
        let phone = Phone { relay_key, ..Phone::waiting(&link) };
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
        // Whether the key is the relay's is asked only when 使用 takes it (it opens a room); here, only whether one is wanted.
        let keyless = self.settings.phone_relay_key.trim().is_empty();
        cx.spawn(async move |this, cx| {
            let mut backoff = Backoff::default();
            loop {
                let to = relay.clone();
                let said = cx.background_executor().spawn(async move { wisp_net::relay::greet(&to).and_then(|keyed| if keyed && keyless { Err(Greet::KeyWanted) } else { Ok(()) }) }).await;
                let Ok(going) = this.update(cx, |this, cx| {
                    if !on_show(this) { return false }
                    this.phones.reach = match said.clone() {
                        Ok(_) => Reach::There,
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

    /// 使用: the address and key as typed, checked (`greet_with_key`: a relay of ours, of this version, and on one set up
    /// with a key, the key taken) and kept once they work. Nothing is kept while it is checked, so a typo never moves
    /// anything. An empty address is taken as it is: no relay.
    fn phone_relay_use(&mut self, cx: &mut Context<Self>) {
        let (Some(address), Some(key)) = (&self.phones.relay, &self.phones.relay_key) else { return };
        let typed = address.read(cx).text().trim().trim_end_matches('/').to_string();
        let key = key.read(cx).text().trim().to_string();
        if relay_problem(&typed).is_some() || self.phones.trying { return }
        if typed.is_empty() { return self.phone_relay_take(typed, String::new(), cx) }
        (self.phones.trying, self.phones.tried) = (true, None);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (to, with) = (typed.clone(), key.clone());
            let said = cx.background_executor().spawn(async move { wisp_net::relay::greet_with_key(&to, &with) }).await;
            this.update(cx, |this, cx| {
                this.phones.trying = false;
                match said {
                    Ok(true) => this.phone_relay_take(typed, key, cx),
                    // A relay that wants no key keeps none: a key typed for another is not sent to this one.
                    Ok(false) => {
                        if let Some(input) = this.phones.relay_key.clone() { input.update(cx, |input, cx| input.set_text("", cx)) }
                        this.phone_relay_take(typed, String::new(), cx)
                    }
                    Err(why) => {
                        this.phones.tried = Some(Tried { relay: typed, key, why });
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// A relay and its key kept: the pairings made through it take the key, the desk starts anew with it, and the phones
    /// paired another way are told of, not moved (a pairing keeps the relay it was made through).
    fn phone_relay_take(&mut self, relay: String, key: String, cx: &mut Context<Self>) {
        let moved = relay != self.settings.phone_relay;
        (self.settings.phone_relay, self.settings.phone_relay_key) = (relay, key);
        let now = relay_of(&self.settings);
        for phone in &mut self.settings.phones {
            if phone.relay.trim_end_matches('/') == now { phone.relay_key = self.settings.phone_relay_key.clone() }
        }
        self.save_settings(cx);
        self.phones.tried = None;
        self.phones_proxy_changed(cx);
        cx.notify();
        let behind = paired(&self.settings.phones).iter().filter(|phone| route_said(phone, &self.settings).is_some()).count();
        let said = if !ways(&self.settings).far {
            t("不再经过中转服务器：手机只在本机网络里连得到这台电脑。").to_string()
        } else if !moved {
            t("已换上新的密钥。").to_string()
        } else if behind > 0 {
            tn!("已换成这个中转。之前配对的 {n} 台手机下次连上这台电脑时跟着换过来，列表里写着它们现在走的路；一直没换过来的，在手机上取消配对，再扫一次码。", "Now using this relay. {n} paired before move to it the next time they reach this computer; the list says their way now. One that never moves over: unpair it on the phone and scan a code again.", behind, "phone")
        } else {
            t("已换成这个中转：以后配对的手机经过它连到这台电脑。").to_string()
        };
        self.say(said, cx);
    }

    /// 设置 › 手机 opened: its fields made the first time, and the relay asked about.
    pub(crate) fn phones_page_opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phones.relay.is_none() {
            // The placeholder relay is no address to show anyone: the field then hints only at the form of one.
            let hint = if relay_placeholder(remote::RELAY) { "https://" } else { remote::RELAY };
            let input = cx.new(|cx| TextInput::new(hint, cx).with_text(&self.settings.phone_relay));
            let key = cx.new(|cx| {
                let mut key = TextInput::new(t("没有就空着"), cx).with_text(&self.settings.phone_relay_key);
                key.masked = true;
                key
            });
            // What is typed only changes what the page says until 使用 takes it.
            let heard = |_: &mut Workspace, _: &Entity<TextInput>, event: &InputEvent, _: &mut Window, cx: &mut Context<Workspace>| if *event == InputEvent::Changed { cx.notify() };
            self.phones._typed = vec![cx.subscribe_in(&input, window, heard), cx.subscribe_in(&key, window, heard)];
            (self.phones.relay, self.phones.relay_key) = (Some(input), Some(key));
        }
        self.phone_files_read(cx);
        self.phones_ask_relay(cx);
    }

    /// `phone:relay=<url>` (`dev.rs`): typed into 中转服务器, and 使用 pressed.
    #[cfg(debug_assertions)]
    pub(crate) fn dev_phone_relay(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.phones.relay.clone() { input.update(cx, |input, cx| input.set_text(url, cx)) }
        self.phone_relay_use(cx);
    }

    /// `phone:type=<url>` (`dev.rs`): typed into 中转服务器, not taken.
    #[cfg(debug_assertions)]
    pub(crate) fn dev_phone_type(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.phones.relay.clone() { input.update(cx, |input, cx| input.set_text(url, cx)) }
    }

    /// `phone:key=<key>` (`dev.rs`): typed into 密钥, not taken.
    #[cfg(debug_assertions)]
    pub(crate) fn dev_phone_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(input) = self.phones.relay_key.clone() { input.update(cx, |input, cx| input.set_text(key, cx)) }
    }

    /// The link of the pairing on show (`phone:pair=<file>`).
    #[cfg(debug_assertions)]
    pub(crate) fn pairing_link(&self) -> Option<String> {
        self.phones.waiting.as_ref().map(|waiting| waiting.link.url())
    }

    // ---- drawing

    pub(crate) fn phone_page(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.settings.phone_on;
        let typed = self.phones.relay.as_ref().map(|input| input.read(cx).text().trim().trim_end_matches('/').to_string()).unwrap_or_default();
        let typed_key = self.phones.relay_key.as_ref().map(|input| input.read(cx).text().trim().to_string()).unwrap_or_default();
        let problem = relay_problem(&typed);
        let relay = relay_of(&self.settings);
        // What is typed and not taken yet: the page says what 使用 would do, not how the relay kept is.
        let changed = typed != self.settings.phone_relay || typed_key != self.settings.phone_relay_key;
        let tried = self.phones.tried.as_ref().filter(|tried| tried.relay == typed && tried.key == typed_key);
        let said: (SharedString, Hsla) = if let Some(problem) = problem {
            (t(problem).into(), Theme::danger())
        } else if self.phones.trying {
            (t("正在检查…").into(), Theme::text_tertiary())
        } else if let Some(tried) = tried {
            greet_said(&tried.why)
        } else if changed && !typed.is_empty() {
            (t("按「使用」检查它：连得上才换过去，在那之前什么都不变。").into(), Theme::text_tertiary())
        } else if relay_placeholder(&relay) {
            // Not wrong, and not needed: what it is for, for whom.
            (t("在哪里都连得到（可选）：经过你自己的中转服务器连到这台电脑。把它的地址填在这里。").into(), Theme::text_tertiary())
        } else if !on {
            (t("手机连接关着，不会连接中转服务器。").into(), Theme::text_tertiary())
        } else {
            match &self.phones.reach {
                Reach::Unknown | Reach::Asking => (t("正在连接…").into(), Theme::text_tertiary()),
                Reach::There => (t("连得上。").into(), Theme::success()),
                Reach::Away(why) => greet_said(why),
            }
        };
        let small = |text: SharedString, color: Hsla| div().text_size(text_px(12.)).line_height(text_px(17.)).text_color(color).child(text).into_any_element();
        let mut lines = vec![small(said.0, said.1)];
        if problem.is_none() && let Some(noted) = remote::relay_note(&typed) { lines.push(small(t(noted).into(), Theme::text_tertiary())) }
        let field = |input: &Option<Entity<TextInput>>, wrong: bool| match input {
            Some(input) => field_of(input, 280., wrong, window, cx),
            None => div(),
        };
        let wrong_key = matches!(tried.map(|tried| &tried.why), Some(Greet::KeyWanted | Greet::KeyRefused(_)));
        let (address, key) = (field(&self.phones.relay, problem.is_some() || (tried.is_some() && !wrong_key)), field(&self.phones.relay_key, wrong_key));
        // Said before the change is taken: the phones paired through the relay kept now follow it only once they reached
        // the computer again, through this relay or at home.
        let mut use_lines = vec![];
        if changed && typed != self.settings.phone_relay && ways(&self.settings).far {
            let (through, home) = paired_through(&self.settings.phones, &relay);
            if through > 0 {
                let mut warned = tn!("换过去之后，经现在这个中转配对的 {n} 台手机要再连上这台电脑一次，才跟着换过去：现在这个中转先停了的话，它们只能在本机网络里连上，或者重新扫码。", "After the change, {n} paired through the current relay move over only once they reach this computer again: if the current relay stops first, they can reach it only over Local network, or by scanning a code again.", through, "phone");
                if home > 0 { warned = format!("{warned}{}", tn!("其中 {n} 台也走本机网络，在家里照常能用。", " Of these, {n} can still reach it over Local network at home.", home, "phone")) }
                use_lines.push(small(warned.into(), Theme::text_secondary()));
            }
        }
        // One quiet way to learn how to get one; nothing walks the person through it.
        use_lines.push(div().id("relay-how").text_size(text_px(12.)).line_height(text_px(17.)).text_color(Theme::accent()).cursor_pointer().hover(|d| d.underline()).child(t("怎样得到一个中转")).on_click(self.on(Cmd::Phone(Do::RelayHow), cx)).into_any_element());
        let usable = changed && problem.is_none() && !self.phones.trying;
        let label = if typed.is_empty() && !self.settings.phone_relay.is_empty() { t("不用中转") } else { t("使用") };
        let use_button = if usable { button("phone-relay-use", label).on_click(self.on(Cmd::Phone(Do::UseRelay), cx)) } else { button("phone-relay-use", label).opacity(0.5).cursor_default() };
        // The way a phone comes first: on the same network, with nothing else to run; a relay is for elsewhere.
        let (link_said, to_do) = link_said(&self.settings);
        let link = group(None, vec![
            row_said(t("手机连接"), Some((t(link_said).into(), if to_do { Theme::danger() } else { Theme::text_tertiary() })), switch("phone-on", on).on_click(self.on(Cmd::Phone(Do::Toggle), cx))).into_any_element(),
            row_said(t("本机网络"), Some(self.near_said()), switch("phone-near", self.settings.phone_near).on_click(self.on(Cmd::Phone(Do::Near), cx))).into_any_element(),
        ]);
        let remind = group(None, vec![
            row_said(t("做完时提醒手机"), Some((t("Wisp Study 不在最前面时，助手答完、筛选这类工作做完，或者助手在等你同意，配对的手机会收到提醒，点开就能在手机上接着看。").into(), Theme::text_tertiary())), switch("phone-remind", !self.settings.phone_quiet).on_click(self.on(Cmd::Phone(Do::Remind), cx))).into_any_element(),
        ]);
        // 在外面也能连: a relay of one's own, its key if it has one, and one press that checks them and takes them.
        let far = group(Some(t("在外面也能连")), vec![
            row_lines(t("中转服务器"), lines, address).into_any_element(),
            row(t("密钥"), Some(t("可选：中转服务器设了密钥时才填。它只留在这台电脑上，不交给手机。").into()), key).into_any_element(),
            row_lines(t("使用这个中转"), use_lines, use_button).into_any_element(),
        ]);
        let targets = paired(&self.settings.phones);
        let mut rows: Vec<AnyElement> = targets.iter().copied()
            .enumerate()
            .map(|(i, phone)| {
                let seen = if phone.seen_at.is_empty() { t("还没有用过").to_string() } else { tf!("最近使用：{}", "Last used: {}", when(&phone.seen_at)) };
                // What it is beside when it was used, quieter than its name: a phone that did not say is only a phone.
                let seen = match platform_word(&phone.platform) {
                    Some(word) => format!("{word} · {seen}"),
                    None => seen,
                };
                // A phone that does not go the way a new pairing would, after the address changed.
                let seen = match route_said(phone, &self.settings) {
                    Some(route) => format!("{seen} · {}", t(route)),
                    None => seen,
                };
                let (waits, buttons) = self.phone_file_controls(phone, i, cx);
                let actions = div().flex().flex_wrap().gap(px(6.))
                    .children(buttons)
                    .child(button(("phone-unpair", i), t("取消配对")).on_click(self.on(Cmd::Phone(Do::AskUnpair(phone.secret.clone())), cx)));
                let lines = [Some(seen.into()), waits].into_iter().flatten().map(|said| small(said, Theme::text_tertiary())).collect();
                row_lines(destination(&targets, i), lines, actions).into_any_element()
            })
            .collect();
        let offered = pairing_offered(&self.settings);
        let pair = if offered.is_ok() {
            button("phone-pair", t("配对…")).on_click(self.on(Cmd::Phone(Do::Pair), cx))
        } else {
            button("phone-pair", t("配对…")).opacity(0.5).cursor_default()
        };
        rows.push(row(t("配对新手机"), Some(t(offered.err().unwrap_or("用手机上的 Wisp Study 扫一个二维码。")).into()), pair).into_any_element());
        div()
            .flex()
            .flex_col()
            .w(px(self.column_width(window)))
            .gap(px(24.))
            .child(link)
            .child(far)
            .child(group(Some(t("配对")), rows))
            .child(group(Some(t("手写签名")), vec![self.ink_row(cx)]))
            .child(remind)
            .children(self.apps_line("phone-page-app", cx))
            .child(note(t("手机连接时，电脑需要开着、没有睡眠并且运行着 Wisp Study。已收到的待读 PDF 可以离线看。")))
            // What the system asks when the relay first listens is said before it asks.
            .when(self.settings.phone_near, |page| page.child(note(t("本机网络只在手机和电脑连着同一个网络（比如同一个 Wi-Fi）时有用。打开后系统可能会问是否允许 Wisp Study 接受传入的网络连接：选「允许」，手机才连得上；手机第一次连过来时，也会问是否允许它访问本地网络。"))))
            .into_any_element()
    }

    /// Where the phone apps are had, as links, those of `remote::IOS_APP` and `remote::ANDROID_APP` that are set; nothing
    /// when neither is.
    fn apps_line(&self, id: &'static str, cx: &mut Context<Self>) -> Option<Div> {
        let sources = app_sources(remote::IOS_APP, remote::ANDROID_APP);
        if sources.is_empty() { return None }
        let links = sources.into_iter().enumerate().map(|(i, (name, url))| div().id((id, i)).text_color(Theme::accent()).cursor_pointer().hover(|d| d.underline()).child(t(name)).on_click(self.on(Cmd::OpenUrl(url), cx)));
        Some(div().flex().flex_wrap().gap(px(12.)).px(px(4.)).text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("手机上的 Wisp Study：")).children(links))
    }

    /// The line under 本机网络: what it is, where it listens, or why it does not.
    fn near_said(&self) -> (SharedString, Hsla) {
        if !self.settings.phone_near || !self.settings.phone_on {
            return (t("在家里或办公室：手机和这台电脑连着同一个网络（同一个 Wi-Fi）时直接连过来，不需要别的东西。").into(), Theme::text_tertiary());
        }
        if let Some(near) = &self.phones.near {
            if let Some(address) = &near.address { return (tf!("在 {}（安卓手机用 {}）等手机连过来。", "Phones connect at {} (Android phones at {}).", near.url, address).into(), Theme::success()) }
            return (tf!("在 {} 等手机连过来。", "Phones connect at {}.", near.url).into(), Theme::success())
        }
        if let Some(why) = &self.phones.near_failed { return (why.clone().into(), Theme::danger()) }
        // The desk runs only with a phone to answer, and its relay with it.
        (t("有配对的手机时才运行。").into(), Theme::text_tertiary())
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
                        .children(self.apps_line("pair-app", cx))
                        .child(code)
                        // What decides whether to go on comes before the link, which is for a phone without a camera:
                        // at a large interface font the link takes six lines.
                        .child(line("配对后，这台手机可以查看这台电脑上的文献库、读 PDF 和以前的对话，向这里的助手提问，按 DOI 或链接添加文献，生成播客，接收你选择的 PDF，也能把手写签名发到电脑。需要你同意的助手操作仍要回到电脑上做。"))
                        .child(line("手机和电脑之间的内容都经过加密；经过中转服务器时，它只负责转交，读不到。"))
                        .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("二维码 10 分钟内有效，只能配对一台手机；关掉这个窗口，它就作废。没有相机（比如模拟器）时，复制下面的链接粘贴过去。")))
                        .child(link),
                )
                .child(div().flex().flex_none().justify_end().px(px(20.)).py(px(14.)).child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx)))),
        )
    }

    /// 怎样得到一个中转: a server of one's own running `wisp relay`, and a Cloudflare Worker on one's own account, side by
    /// side, each in a few plain steps, what it asks of the person, and where its full instructions are. Nothing here
    /// logs in anywhere or runs anything: the page takes an address and checks it.
    pub(crate) fn render_relay_how(&self, cx: &mut Context<Self>) -> Div {
        let column = |id: &'static str, title: &'static str, steps: [&'static str; 4], needs: &'static str, guide: String, cx: &mut Context<Self>| {
            let steps = steps.into_iter().enumerate().map(|(i, step)| {
                div().flex().gap(px(4.)).child(div().flex_none().w(text_px(16.)).text_color(Theme::text_tertiary()).child(format!("{}.", i + 1))).child(div().flex_1().min_w_0().child(t(step)))
            });
            let guide = div().id(id).text_color(Theme::accent()).cursor_pointer().hover(|d| d.underline()).child(t("完整的说明")).on_click(self.on(Cmd::OpenUrl(guide), cx));
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(312.))
                .gap(px(8.))
                .p(px(14.))
                .rounded(px(10.))
                .bg(Theme::bg_sunken())
                .line_height(text_px(20.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(t(title)))
                // What it asks of the person comes before how: it is what decides between the two.
                .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_secondary()).child(t(needs)))
                .children(steps)
                .child(div().text_size(text_px(12.)).child(guide))
        };
        let server = column(
            "relay-how-server",
            "自己的服务器",
            [
                "准备一台一直开着、在外面也连得到的服务器（比如一台云服务器），和一个指向它的域名。",
                "把 Wisp Study 的命令行 wisp 放到服务器上运行 wisp relay；只给自己用，就在环境变量 WISP_RELAY_KEY 里设一个密钥。",
                "用 nginx 或 Caddy 给它加上 HTTPS，证书由它们自己申请。",
                "把 https:// 开头的地址（和密钥，如果设了）填到「在外面也能连」里，按「使用」。",
            ],
            "要准备的：一台一直开着的服务器，一个域名和 HTTPS。",
            remote::relay_guide(env!("CARGO_PKG_VERSION")),
            cx,
        );
        let worker = column(
            "relay-how-worker",
            "Cloudflare Worker",
            [
                "注册一个 Cloudflare 账号，免费的就够。",
                "照着说明，把 Wisp Study 的中转部署成你账号上的一个 Worker，可以给它设一个密钥。",
                "在中国大陆用：把你自己的域名加到 Cloudflare，给这个 Worker 绑上它。",
                "把 https:// 开头的地址（和密钥，如果设了）填到「在外面也能连」里，按「使用」。",
            ],
            "要准备的：一个 Cloudflare 账号；在中国大陆，还要一个你自己的域名。",
            // The tutorial on the project page, in the language of the window, at its section on Cloudflare: it walks
            // through the deploy, a domain of one's own and the key.
            format!("{}#cloudflare", wisp_core::tutorial::page_url(Some("phone"), crate::i18n::is_english())),
            cx,
        );
        ui::dialog(680.)
            .child(ui::dialog_title(t("怎样得到一个中转")))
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
                    .child(div().text_color(Theme::text_secondary()).line_height(text_px(20.)).child(t("中转服务器替手机和这台电脑转交内容，手机在哪里都连得到这台电脑。它要你自己来运行，有两种办法，选一种：")))
                    .child(div().flex().gap(px(16.)).child(server).child(worker))
                    .child(div().text_size(text_px(12.)).line_height(text_px(18.)).text_color(Theme::text_tertiary()).child(t("两种都只转交加了密的内容，读不到手机和电脑之间说了什么。在家里用，打开本机网络就够了，不需要中转。"))),
            )
            .child(div().flex().flex_none().justify_end().px(px(20.)).py(px(14.)).child(ui::secondary_button("modal-cancel", crate::i18n::tc("dialog.close", "关闭")).on_click(self.on(Cmd::CloseModal, cx))))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::{Code, Hello, QUIET, Ways, answer_after, app_sources, forget, hello, left, line_state, link_relays, link_said, moved, paired, pairing_offered, platform_word, paired_through, relay_of, relay_problem, route_said, runs, seen, ways};
    use crate::chat_state::ChatItem;
    use std::time::Duration;
    use wisp_core::remote::{self, Device, Link, Phone};
    use wisp_core::settings::Settings;

    fn tool(result: Option<(&str, bool)>) -> ChatItem {
        ChatItem::Tool { call: "文献库概况".into(), result: result.map(|(said, failed)| (said.into(), failed)), images: vec![], input: String::new(), output: String::new() }
    }

    fn user(text: &str) -> ChatItem {
        ChatItem::User { text: text.into(), images: vec![], prompt: String::new(), files: vec![] }
    }

    #[test]
    fn a_phone_is_sent_the_answer_after_its_question_as_one_text() {
        let asked = |last: &str| vec![user("先前的问题"), ChatItem::Answer("先前的回答".into()), user("手机上的问题"), ChatItem::Answer("我先看看。".into()), tool(Some(("完成", false))), ChatItem::Answer(last.into())];
        let messages = asked("");
        // The answer's pieces so far; an empty piece (the next step, nothing written yet) adds nothing.
        assert_eq!(answer_after(&messages, 2), "我先看看。");
        let more = asked("找到了 [P1 p.2]。");
        let grown = answer_after(&more, 2);
        assert_eq!(grown, "我先看看。\n\n找到了 [P1 p.2]。");
        // What was sent before is the beginning of what is sent next, as `remote::Showing` needs.
        assert!(grown.starts_with(&answer_after(&messages, 2)));
        assert_eq!(answer_after(&messages, 5), "");
    }

    #[test]
    fn a_link_names_the_far_relay_and_the_computers_own_beside_or_its_own_alone() {
        let (far, near) = ("https://relay.example.org", "http://mac-mini.local:4880");
        assert_eq!(link_relays(Some(far), Some(near), None), Some((far.to_string(), near.to_string())));
        assert_eq!(link_relays(Some(far), None, None), Some((far.to_string(), String::new())));
        assert_eq!(link_relays(None, Some(near), None), Some((near.to_string(), String::new())));
        assert_eq!(link_relays(None, None, None), None);
        // A `.local` name with an address beside it: an Android phone, which cannot look the name up, still has a way.
        let address = "http://192.168.1.20:4880";
        assert_eq!(link_relays(Some(far), Some(near), Some(address)), Some((far.to_string(), address.to_string())));
        assert_eq!(link_relays(None, Some(near), Some(address)), Some((near.to_string(), address.to_string())));
        assert!(Link::new(near, "Mac").unwrap().with_near(address).url().ends_with("&near=http%3A%2F%2F192.168.1.20%3A4880"));
        // As the phone reads it: `near` only beside a far relay.
        let link = Link::new(far, "Mac").unwrap().with_near(near);
        assert!(link.url().contains("&near=http%3A%2F%2Fmac-mini.local%3A4880"), "{}", link.url());
        assert!(!Link::new(near, "Mac").unwrap().with_near("").url().contains("near="));
    }

    #[test]
    fn a_tool_line_is_told_by_its_state() {
        assert_eq!(line_state(&None, false), "running");
        assert_eq!(line_state(&Some(("完成".into(), false)), false), "done");
        assert_eq!(line_state(&Some(("出错".into(), true)), false), "failed");
        // Refused for want of a yes: so to the end, though its result is a failure.
        assert_eq!(line_state(&None, true), "refused");
        assert_eq!(line_state(&Some((super::NOT_FROM_PHONE.into(), true)), true), "refused");
    }

    #[test]
    fn a_phone_paired_another_way_than_the_relay_now_is_said_to_go_on_its_own() {
        let mut settings = Settings::default();
        settings.phone_relay = "https://relay.example.org/".into();
        let far = phone("a", "A");
        let near = Phone { relay: format!("http://192.168.1.20:{}", remote::NEAR_PORT), ..phone("b", "B") };
        // A `wisp relay` on this computer or the network is a far relay all the same: paired through it, the phone
        // follows it, not the local network alone.
        let nearby_far = Phone { relay: "http://127.0.0.1:4891".into(), ..phone("c", "C") };
        // Paired through the relay set now: nothing to say.
        assert_eq!(route_said(&far, &settings), None);
        // Paired on the local network alone: it reaches no farther than that until it learns of the relay.
        assert_eq!(route_said(&near, &settings), Some("只走本机网络，下次在本机网络里连上时换上中转"));
        // Heard on the relay set now (`Heard::Moved`), it is kept there: nothing to say any more.
        assert_eq!(route_said(&Phone { relay: "https://relay.example.org".into(), ..near.clone() }, &settings), None);
        settings.phone_relay = "https://wisp.someone.workers.dev".into();
        assert_eq!(route_said(&far, &settings), Some("还走配对时的中转服务器，下次连上时换到新的"));
        assert_eq!(route_said(&nearby_far, &settings), Some("还走配对时的中转服务器，下次连上时换到新的"));
        // No relay set at all: the local network is the only way there is, and no phone is behind.
        settings.phone_relay = String::new();
        assert_eq!(route_said(&near, &settings), None);
        assert_eq!(route_said(&far, &settings), None);
    }

    #[test]
    fn a_phone_heard_on_the_relay_now_is_kept_there_with_its_key() {
        let far = "https://relay.example.org";
        let mut phones = vec![Phone { relay: format!("http://192.168.1.20:{}", remote::NEAR_PORT), ..phone("a", "A") }, phone("b", "B")];
        assert!(moved(&mut phones, "a", far, far, "k"));
        assert_eq!((phones[0].relay.as_str(), phones[0].relay_key.as_str()), (far, "k"));
        // Told again, or of a pairing not here: nothing changes.
        assert!(!moved(&mut phones, "a", far, far, "k"));
        assert!(!moved(&mut phones, "z", far, far, "k"));
        // A relay that is not the one used now (the setting changed meanwhile) takes no key of another.
        assert!(moved(&mut phones, "b", "https://other.example.org", far, "k"));
        assert_eq!((phones[1].relay.as_str(), phones[1].relay_key.as_str()), ("https://other.example.org", ""));
    }

    #[test]
    fn the_phones_a_change_of_relay_leaves_behind_are_counted_and_those_at_home_apart() {
        let far = "https://relay.example.org";
        let phones = vec![
            phone("a", "A"),
            Phone { near: format!("http://desk.local:{}", remote::NEAR_PORT), ..phone("b", "B") },
            Phone { relay: format!("http://192.168.1.20:{}", remote::NEAR_PORT), ..phone("c", "C") },
            Phone { relay: "https://other.example.org".into(), ..phone("d", "D") },
            // Waiting for its hello: not paired yet.
            Phone { device: String::new(), ..phone("e", "") },
        ];
        assert_eq!(paired_through(&phones, far), (2, 1));
        assert_eq!(paired_through(&phones, &format!("{far}/")), (2, 1));
        assert_eq!(paired_through(&phones, ""), (0, 0));
        assert_eq!(paired_through(&phones, &format!("http://192.168.1.20:{}", remote::NEAR_PORT)), (0, 0));
    }

    fn phone(secret: &str, device: &str) -> Phone {
        Phone { device: device.into(), name: format!("phone {secret}"), secret: secret.into(), relay: "https://relay.example.org".into(), paired_at: "2026-12-08T10:00:00Z".into(), ..Default::default() }
    }

    #[test]
    fn a_pairing_is_offered_once_a_phone_has_a_way_to_the_computer() {
        let mut settings = Settings::default();
        // As shipped: no far relay (the placeholder), nothing on.
        assert_eq!(ways(&settings), Ways { far: false, near: false });
        assert_eq!(pairing_offered(&settings), Err("先打开手机连接。"));
        assert!(!link_said(&settings).1, "off, it says what it does");
        // On with no way: it says what to turn on, and no pairing is offered.
        settings.phone_on = true;
        assert!(link_said(&settings).1);
        assert!(link_said(&settings).0.contains("本机网络"));
        assert_eq!(pairing_offered(&settings), Err("先打开本机网络，或者填一个中转服务器。"));
        // 本机网络 is a way on its own.
        settings.phone_near = true;
        assert_eq!(ways(&settings), Ways { far: false, near: true });
        assert!(!link_said(&settings).1);
        assert_eq!(pairing_offered(&settings), Ok(()));
        // So is a relay typed, but not one that cannot be one.
        settings.phone_near = false;
        settings.phone_relay = "http://relay.example.org".into();
        assert!(!ways(&settings).far);
        assert!(pairing_offered(&settings).is_err());
        settings.phone_relay = "https://relay.example.org".into();
        assert_eq!(ways(&settings), Ways { far: true, near: false });
        assert_eq!(pairing_offered(&settings), Ok(()));
        // Off again: nothing is offered, whatever the ways.
        settings.phone_on = false;
        assert!(pairing_offered(&settings).is_err());
        // The placeholder this build has is no way until the owner names the relay.
        settings.phone_relay = String::new();
        assert_eq!(relay_of(&settings), remote::RELAY);
        assert!(!ways(&settings).far);
    }

    #[test]
    fn the_phone_apps_are_shown_where_they_are_set() {
        assert!(app_sources("", " ").is_empty());
        // Through TestFlight, the iPhone's says it is in testing; from elsewhere (the App Store) it is the iPhone's.
        assert_eq!(app_sources("https://testflight.apple.com/join/x", ""), [("iPhone（测试版，经 TestFlight 安装）", "https://testflight.apple.com/join/x".to_string())]);
        assert_eq!(app_sources("https://apps.apple.com/app/id1", "b").iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["iPhone", "Android（APK 安装包）"]);
        // As this build has them: both, the iPhone's in testing, and every label has its English.
        let shown = app_sources(remote::IOS_APP, remote::ANDROID_APP);
        assert_eq!(shown.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["iPhone（测试版，经 TestFlight 安装）", "Android（APK 安装包）"]);
        for (name, _) in shown { assert_ne!(crate::i18n::translate(wisp_core::settings::Language::En, name), name, "missing translation: {name}") }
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
        assert!(!runs(&settings, false), "off");
        assert!(!runs(&settings, true), "off, even with a pairing on show");
        settings.phone_on = true;
        assert!(runs(&settings, false));
        settings.phones.retain(|p| p.device.is_empty());
        assert!(!runs(&settings, false), "nobody to answer");
        assert!(runs(&settings, true), "a pairing on show");
    }

    #[test]
    fn a_hello_pairs_the_waiting_and_names_the_known() {
        let link = Link::new("http://127.0.0.1:4879", "desk").unwrap();
        let waiting = Phone::waiting(&link);
        let mut phones = vec![phone("b", "device-b")];
        let device = Device { id: "device-new".into(), name: " 书房的手机 ".into(), app: "1.0".into(), platform: "android".into(), ..Default::default() };
        // Not the one waiting, not one held: nothing.
        assert_eq!(hello(&mut phones, Some(&waiting), "other", &device, "2026-12-08T11:00:00Z"), Hello::Unknown);
        assert_eq!(phones.len(), 1);
        assert_eq!(hello(&mut phones, Some(&waiting), &waiting.secret, &device, "2026-12-08T11:00:00Z"), Hello::Paired("书房的手机".into()));
        let paired = phones.iter().find(|p| p.secret == waiting.secret).unwrap();
        assert_eq!((paired.device.as_str(), paired.name.as_str(), paired.platform.as_str(), paired.relay.as_str(), paired.seen_at.as_str()), ("device-new", "书房的手机", "android", "http://127.0.0.1:4879", "2026-12-08T11:00:00Z"));
        assert_eq!(paired.paired_at, waiting.paired_at);
        // An app of before 待读 says nothing of it, and is offered no PDF until it does.
        assert!(!paired.reading);
        assert_eq!(hello(&mut phones, None, &waiting.secret, &Device { reading: true, ..device.clone() }, "2026-12-08T11:30:00Z"), Hello::Again);
        assert!(phones.iter().find(|p| p.secret == waiting.secret).unwrap().reading);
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
