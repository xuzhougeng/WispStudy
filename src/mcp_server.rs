//! MCP 服务 (设置 › 通用): the window serves its libraries to the AI clients on this computer, over HTTP on a port of its
//! own (`wisp_net::mcp_serve`), from when the person starts it, or from the app's start on, until it is stopped or the
//! app quits. The tools are those of `wisp mcp`, which a client runs by itself and which needs none of this; not to be
//! confused with 设置 › 自定义 › MCP, the servers of others this app's assistant calls.
//!
//! 接入 AI 客户端 (`wisp_core::connect`) is the other way to the same tools: `wisp mcp` written into the settings of
//! Claude Code, Claude, Codex or WorkBuddy with one click, which then start it themselves, window or no window.

use crate::app::{Cmd, Workspace};
use crate::i18n::{t, tc};
use crate::settings::{button, field_of, group, note, row, row_said, switch};
use crate::theme::Theme;
use gpui::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use wisp_core::connect::{self, Client, Entry, Places, State};
use wisp_core::mcp;
use wisp_net::mcp_serve::{self, Running};

#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Start,
    Stop,
    /// 随 Wisp Study 启动: from the next start of the app on; what runs or does not run now stays as it is.
    ToggleAutostart,
    /// What a client's settings are given, onto the clipboard.
    CopyConfig,
    /// `wisp mcp` written into a client's settings (`true`), or taken out of them.
    Connect(Client, bool),
}

/// The server, if it runs, and why it did not start when last asked.
#[derive(Default)]
pub(crate) struct Served {
    running: Option<Running>,
    failed: Option<String>,
    /// The clients installed here and how each stands, as last read (`read_clients`); empty until then.
    clients: Vec<(Client, State)>,
    /// The client being written to.
    busy: Option<Client>,
}

impl Served {
    /// The data folder is another one now.
    pub(crate) fn follow(&self, root: &Path) {
        if let Some(running) = &self.running { running.set_root(root) }
    }
}

/// The port typed, if it is one a program may take without being the system's.
fn port_of(typed: &str) -> Option<u16> {
    typed.trim().parse().ok().filter(|port| *port >= 1024)
}

/// What a client is given: the `wisp` beside this program (none in a build without it), with the data folder the
/// app runs on when it was given one (`WISP_STUDY_HOME`), so the client opens the same libraries.
fn entry() -> Option<Entry> {
    let wisp = wisp_core::extension::wisp_beside(&std::env::current_exe().ok()?)?;
    let home = wisp_core::settings::env("HOME").filter(|home| !home.trim().is_empty()).map(PathBuf::from);
    Some(Entry::new(&wisp, home.as_deref()))
}

/// How each client installed here stands, from its file; off the main thread (Claude Code's file may be large).
fn clients_now() -> Vec<(Client, State)> {
    let (places, entry) = (Places::here(), entry());
    connect::CLIENTS
        .into_iter()
        .filter(|client| places.folder(*client).is_dir())
        .map(|client| {
            let Some(entry) = &entry else { return (client, State::Off) };
            let text = std::fs::read_to_string(places.file(client)).ok();
            (client, connect::state(client, text.as_deref(), entry))
        })
        .collect()
}

/// `claude`, where it is: the places it installs to, then the PATH this program was given.
fn claude() -> Option<PathBuf> {
    let home = dirs::home_dir().unwrap_or_default();
    let on_path = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).map(|dir| dir.join(format!("claude{}", std::env::consts::EXE_SUFFIX))).collect::<Vec<_>>()).unwrap_or_default();
    connect::claude_places(&home).into_iter().chain(on_path).find(|path| path.is_file())
}

fn run_claude(claude: &Path, args: &[String]) -> std::io::Result<std::process::Output> {
    let mut command = std::process::Command::new(claude);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // A console program: CREATE_NO_WINDOW keeps its window away.
        command.creation_flags(0x0800_0000);
    }
    command.output()
}

/// Our server put into `client`'s settings (`on`) or taken out; the error is a sentence for the person.
fn connect_client(client: Client, on: bool) -> Result<(), String> {
    let entry = entry().ok_or_else(|| t("找不到应用旁边的 wisp 命令，没法接入。").to_string())?;
    let places = Places::here();
    if client == Client::ClaudeCode {
        let claude = claude().ok_or_else(|| t("找不到 claude 命令。请先安装 Claude Code 的命令行。").to_string())?;
        // An entry of our name is taken out first: `add-json` refuses to write over one.
        let removed = run_claude(&claude, &connect::claude_remove());
        if !on { return removed.map(|_| ()).map_err(|err| err.to_string()) }
        let output = run_claude(&claude, &connect::claude_add(&entry)).map_err(|err| err.to_string())?;
        if output.status.success() { return Ok(()) }
        let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if said.is_empty() { String::from_utf8_lossy(&output.stdout).trim().to_string() } else { said });
    }
    let file = places.file(client);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.to_string()),
    };
    let written = connect::written(client, text.as_deref(), on.then_some(&entry)).map_err(|err| tf!("{} 的设置文件读不出来（{err:#}），没有改动它。", "The settings file of {} could not be read ({err:#}); it was left as it was.", client.name()))?;
    if let Some(dir) = file.parent() { std::fs::create_dir_all(dir).map_err(|err| err.to_string())? }
    // Beside it first, so that the client never reads half of it.
    let beside = file.with_extension("wisp-study-tmp");
    std::fs::write(&beside, written).and_then(|()| std::fs::rename(&beside, &file)).map_err(|err| err.to_string())
}

impl Workspace {
    pub(crate) fn run_mcp(&mut self, what: Do, cx: &mut Context<Self>) {
        match what {
            Do::Start => self.mcp_start(cx),
            Do::Stop => self.mcp.running = None,
            Do::ToggleAutostart => {
                self.settings.mcp_autostart = !self.settings.mcp_autostart;
                self.save_settings(cx);
            }
            Do::Connect(client, on) => return self.connect_client(client, on, cx),
            Do::CopyConfig => {
                let Some(running) = &self.mcp.running else { return };
                cx.write_to_clipboard(ClipboardItem::new_string(mcp::client_config(&running.url(), &self.settings.mcp_token)));
                self.say(t("已复制。粘贴到 AI 客户端的 MCP 配置里；其中的令牌不要给别人。"), cx);
            }
        }
        cx.notify();
    }

    /// Start it, with a token made the first time. One that cannot start says so over the window too: at the app's
    /// start the page that says it is not on show.
    pub(crate) fn mcp_start(&mut self, cx: &mut Context<Self>) {
        if self.mcp.running.is_some() { return }
        if self.settings.mcp_token.is_empty() {
            match mcp::new_token() {
                Ok(token) => self.settings.mcp_token = token,
                Err(why) => return self.fail(why, cx),
            }
            self.save_settings(cx);
        }
        let port = self.settings.mcp_port;
        match mcp_serve::start(port, &self.settings.mcp_token, &self.root, Arc::new(crate::nap::awake)) {
            Ok(running) => (self.mcp.running, self.mcp.failed) = (Some(running), None),
            Err(err) => {
                let why = if err.kind() == std::io::ErrorKind::AddrInUse { tf!("端口 {port} 已被别的程序占用，请换一个端口。", "Port {port} is in use by another program; choose another port.") } else { tf!("无法使用端口 {port}：{err}", "Cannot use port {port}: {err}") };
                self.fail(tf!("MCP 服务没有启动：{why}", "The MCP server did not start: {why}"), cx);
                self.mcp.failed = Some(why);
            }
        }
        cx.notify();
    }

    /// How the clients installed here stand, read anew: when 设置 › 通用 is opened, and when the window comes back
    /// from another program, which may have changed its settings.
    pub(crate) fn read_clients(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async { clients_now() });
        cx.spawn(async move |this, cx| {
            let clients = work.await;
            this.update(cx, |this, cx| {
                this.mcp.clients = clients;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn connect_client(&mut self, client: Client, on: bool, cx: &mut Context<Self>) {
        if self.mcp.busy.is_some() { return }
        self.mcp.busy = Some(client);
        cx.notify();
        let work = cx.background_executor().spawn(async move { (connect_client(client, on), clients_now()) });
        cx.spawn(async move |this, cx| {
            let (done, clients) = work.await;
            this.update(cx, |this, cx| {
                (this.mcp.busy, this.mcp.clients) = (None, clients);
                let name = client.name();
                match done {
                    Err(why) => this.fail(tf!("没能接入 {name}：{why}", "Could not connect {name}: {why}"), cx),
                    Ok(()) if !on => this.say(tf!("已从 {name} 断开。", "Disconnected from {name}."), cx),
                    Ok(()) if client.asks_trust() => this.say(tf!("已写入 {name}。在 {name} 的 连接器 › 自定义连接器 里找到 wisp-study，点「信任」后就可以在那里问这里的文献库。", "Added to {name}. In {name}, open Connectors › Custom connectors, find wisp-study and press Trust; then ask it about your libraries."), cx),
                    Ok(()) if client.reads_at_start() => this.say(tf!("已接入 {name}。退出 {name} 再打开后，就可以在那里问这里的文献库。", "Connected to {name}. Quit and reopen {name}, then ask it about your libraries."), cx),
                    Ok(()) => this.say(tf!("已接入 {name}。在 {name} 里新开一个对话，就可以问这里的文献库。", "Connected to {name}. Start a new conversation in {name} and ask it about your libraries."), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// 接入 AI 客户端: a row for each client installed here.
    fn clients_group(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.mcp.clients.is_empty() { return None }
        let wisp = entry().is_some();
        let rows = self.mcp.clients.iter().map(|(client, state)| {
            let id = client.key();
            let (said, on) = match state {
                State::On => ((t("已接入：在这个客户端里可以直接问这里的文献库。").to_string(), Theme::success()), true),
                State::Off | State::Absent => ((t("未接入").to_string(), Theme::text_tertiary()), false),
                State::Other => ((t("已有一个叫 wisp-study 的设置，指向别处；接入会把它换成这里的。").to_string(), Theme::text_tertiary()), false),
                State::Unreadable(why) => ((tf!("设置文件读不出来（{why}），不会改动它。", "Its settings file could not be read ({why}); it will not be changed."), Theme::danger()), false),
            };
            let busy = self.mcp.busy == Some(*client);
            let control = if !wisp || matches!(state, State::Unreadable(_)) {
                div()
            } else if busy {
                div().child(crate::ui::spinner(SharedString::from(format!("connect-{id}")), 14., Theme::text_tertiary()))
            } else if on {
                div().child(button(SharedString::from(format!("disconnect-{id}")), t("断开")).on_click(self.on(Cmd::Mcp(Do::Connect(*client, false)), cx)))
            } else {
                div().child(button(SharedString::from(format!("connect-{id}")), t("接入")).on_click(self.on(Cmd::Mcp(Do::Connect(*client, true)), cx)))
            };
            row_said(client.name(), Some((said.0.into(), said.1)), control).into_any_element()
        });
        let words = if wisp { t("把 wisp mcp 写进客户端自己的 MCP 设置，由客户端启动它：不用开着这个窗口，也不用令牌。其他设置不动。") } else { t("这个版本旁边没有 wisp 命令，没法接入；请用安装包里的应用。") };
        Some(group(Some(t("接入 AI 客户端")), rows.collect()).child(note(words)))
    }

    /// A port that can be one is kept as it is typed; the server takes it at its next start.
    pub(crate) fn mcp_port_typed(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.settings_view else { return };
        cx.notify();
        let Some(port) = port_of(view.mcp_port.read(cx).text()).filter(|port| *port != self.settings.mcp_port) else { return };
        self.settings.mcp_port = port;
        // What was wrong was wrong with the other port.
        self.mcp.failed = None;
        self.save_settings(cx);
    }

    /// 接入 AI 客户端, when a client is installed here, and MCP 服务.
    pub(crate) fn mcp_group(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(view) = self.settings_view.as_ref() else { return vec![] };
        let (said, controls) = match &self.mcp.running {
            Some(running) => (
                (tf!("正在运行：{}", "Running: {}", running.url()), Theme::success()),
                vec![button("mcp-copy", t("复制配置")).on_click(self.on(Cmd::Mcp(Do::CopyConfig), cx)), button("mcp-stop", t("停止")).on_click(self.on(Cmd::Mcp(Do::Stop), cx))],
            ),
            None => (
                match &self.mcp.failed {
                    Some(why) => (why.clone(), Theme::danger()),
                    None => (t("没有运行。启动后，这台电脑上的 AI 客户端可以读写这里的文献库。").to_string(), Theme::text_tertiary()),
                },
                vec![button("mcp-start", tc("mcp.start", "启动")).on_click(self.on(Cmd::Mcp(Do::Start), cx))],
            ),
        };
        let wrong = port_of(view.mcp_port.read(cx).text()).is_none();
        let port = if wrong {
            Some((t("请填 1024 到 65535 之间的数字。").into(), Theme::danger()))
        } else if self.mcp.running.as_ref().is_some_and(|running| running.port() != self.settings.mcp_port) {
            Some((t("停止后再启动才会换到这个端口，客户端里的配置也要重新复制。").into(), Theme::text_tertiary()))
        } else {
            None
        };
        let rows = vec![
            row_said(t("本机 MCP 服务"), Some((said.0.into(), said.1)), div().flex().items_center().gap(px(8.)).children(controls)).into_any_element(),
            row(t("随 Wisp Study 启动"), Some(t("打开应用时自动启动这个服务。").into()), switch("mcp-autostart", self.settings.mcp_autostart).on_click(self.on(Cmd::Mcp(Do::ToggleAutostart), cx))).into_any_element(),
            row_said(t("端口"), port, field_of(&view.mcp_port, 96., wrong, window, cx)).into_any_element(),
        ];
        let served = group(Some(t("MCP 服务")), rows).child(note(t("只接受这台电脑上带着令牌的请求，令牌在复制的配置里。退出应用后服务随之停止。")));
        self.clients_group(cx).into_iter().chain([served]).collect()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that would bring in gpui's own `test` attribute.
    use super::port_of;

    #[test]
    fn a_port_is_one_a_program_may_take() {
        assert_eq!([" 4878 ", "1024", "65535"].map(port_of), [Some(4878), Some(1024), Some(65535)]);
        assert_eq!(["", "80", "65536", "48x", "-1"].map(port_of), [None; 5]);
    }
}
