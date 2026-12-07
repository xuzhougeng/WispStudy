//! 接入 AI 客户端: `wisp mcp` written into the MCP settings of the AI clients on this computer, so that a person who asks
//! their questions in Claude Code, Claude, Codex or WorkBuddy has the libraries there with one click (设置 › 通用,
//! `src/mcp_server.rs`). Each client keeps its servers in a file of its own, under a name; ours is `wisp-study`, and
//! nothing else of the file is changed: the other servers and settings stay, and a file that cannot be read as what it
//! should be is not written. The command is the `wisp` beside the app (`extension::wisp_beside`), over standard input and
//! output, so the client starts it itself and needs neither the window nor a token.
//!
//! Claude Code's file (`~/.claude.json`) is Claude Code's own state, rewritten by it all the time: it is only read here;
//! the window has `claude mcp add-json` write it (`claude_add`).

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// The name the server is kept under in every client.
pub const NAME: &str = "wisp-study";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Claude,
    Codex,
    WorkBuddy,
}

pub const CLIENTS: [Client; 4] = [Client::ClaudeCode, Client::Claude, Client::Codex, Client::WorkBuddy];

impl Client {
    /// As the client calls itself.
    pub fn name(self) -> &'static str {
        match self {
            Client::ClaudeCode => "Claude Code",
            Client::Claude => "Claude",
            Client::Codex => "Codex",
            Client::WorkBuddy => "WorkBuddy",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Client::ClaudeCode => "claude-code",
            Client::Claude => "claude",
            Client::Codex => "codex",
            Client::WorkBuddy => "workbuddy",
        }
    }

    /// Whether the client reads its servers only when it starts: the person is told to start it again.
    pub fn reads_at_start(self) -> bool {
        matches!(self, Client::Claude)
    }

    /// Whether the client runs a server another program wrote in only after the person trusts it in the client:
    /// WorkBuddy lists it in MCP 服务管理 as waiting for 信任 (its `mcp-approvals.json`, which is not ours to write).
    pub fn asks_trust(self) -> bool {
        matches!(self, Client::WorkBuddy)
    }
}

/// Where a client's files are: the home folder, the system's configuration folder (`~/Library/Application Support`,
/// `%APPDATA%`), and `CODEX_HOME` when it is set.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub home: PathBuf,
    pub config: PathBuf,
    pub codex_home: Option<PathBuf>,
}

impl Places {
    pub fn here() -> Places {
        Places {
            home: dirs::home_dir().unwrap_or_default(),
            config: dirs::config_dir().unwrap_or_default(),
            codex_home: std::env::var_os("CODEX_HOME").filter(|home| !home.is_empty()).map(PathBuf::from),
        }
    }

    /// The folder whose being there says the client is installed.
    pub fn folder(&self, client: Client) -> PathBuf {
        match client {
            Client::ClaudeCode => self.home.join(".claude"),
            Client::Claude => self.config.join("Claude"),
            Client::Codex => self.codex_home.clone().unwrap_or_else(|| self.home.join(".codex")),
            Client::WorkBuddy => self.home.join(".workbuddy"),
        }
    }

    /// The file it keeps its MCP servers in.
    pub fn file(&self, client: Client) -> PathBuf {
        match client {
            Client::ClaudeCode => self.home.join(".claude.json"),
            Client::Claude => self.folder(client).join("claude_desktop_config.json"),
            Client::Codex => self.folder(client).join("config.toml"),
            Client::WorkBuddy => self.folder(client).join("mcp.json"),
        }
    }
}

/// What a client is given to start the server.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub command: String,
    pub args: Vec<String>,
    /// `WISP_STUDY_HOME` when the app runs with one, so the client's `wisp` opens the same libraries.
    pub env: Vec<(String, String)>,
}

impl Entry {
    pub fn new(wisp: &Path, home: Option<&Path>) -> Entry {
        let env = home.map(|home| vec![("WISP_STUDY_HOME".to_string(), home.display().to_string())]).unwrap_or_default();
        Entry { command: wisp.display().to_string(), args: vec!["mcp".into()], env }
    }

    /// As the JSON files keep it (`type` is what Claude Code and WorkBuddy write; Claude's own file has none).
    pub fn json(&self, typed: bool) -> Value {
        let mut entry = Map::new();
        if typed { entry.insert("type".into(), json!("stdio")); }
        entry.insert("command".into(), json!(self.command));
        entry.insert("args".into(), json!(self.args));
        if !self.env.is_empty() { entry.insert("env".into(), Value::Object(self.env.iter().map(|(k, v)| (k.clone(), json!(v))).collect())); }
        Value::Object(entry)
    }
}

/// How a client stands with us.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not installed here.
    Absent,
    /// Installed, with no server of our name.
    Off,
    /// Our name, starting this `wisp` as we would.
    On,
    /// Our name, starting something else: another `wisp`, the window's server over HTTP, an older setting.
    Other,
    /// Its file is there and could not be read; it is not written either.
    Unreadable(String),
}

/// How `client` stands, from its file as it is (`text`, `None` when there is no file).
pub fn state(client: Client, text: Option<&str>, entry: &Entry) -> State {
    let Some(text) = text else { return State::Off };
    let found = match client {
        Client::Codex => toml_entry(text),
        _ => match parse_json(text) {
            Ok(value) => value.get("mcpServers").and_then(|servers| servers.get(NAME)).map(|server| (server["command"].as_str().unwrap_or("").to_string(), server["args"].as_array().map(|args| args.iter().map(|a| a.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default())),
            Err(why) => return State::Unreadable(why.to_string()),
        },
    };
    match found {
        None => State::Off,
        Some((command, args)) if command == entry.command && args == entry.args => State::On,
        Some(_) => State::Other,
    }
}

/// An empty file is an empty object, as a client that has not written one yet would take it.
fn parse_json(text: &str) -> Result<Value> {
    if text.trim().is_empty() { return Ok(json!({})) }
    let value: Value = serde_json::from_str(text).context("不是合法的 JSON")?;
    if !value.is_object() { bail!("不是一个 JSON 对象") }
    if value.get("mcpServers").is_some_and(|servers| !servers.is_object()) { bail!("其中的 mcpServers 不是对象") }
    Ok(value)
}

/// A JSON settings file (Claude, WorkBuddy) with our server put in (`Some`) or taken out (`None`); every other key stays.
pub fn json_with(text: &str, entry: Option<&Entry>, typed: bool) -> Result<String> {
    let mut value = parse_json(text)?;
    let object = value.as_object_mut().expect("an object");
    match entry {
        Some(entry) => {
            let servers = object.entry("mcpServers").or_insert_with(|| json!({}));
            servers.as_object_mut().expect("an object").insert(NAME.into(), entry.json(typed));
        }
        None => {
            if let Some(servers) = object.get_mut("mcpServers").and_then(Value::as_object_mut) { servers.remove(NAME); }
        }
    }
    Ok(serde_json::to_string_pretty(&value)? + "\n")
}

/// Whether a header line of Codex's TOML is our table (`Some(true)`) or one under it (`Some(false)`: its `env`); a
/// quoted name is ours too, and one that only begins like ours is not.
fn ours(line: &str) -> Option<bool> {
    let line = line.trim();
    let inner = line.get(..line.rfind(']')?)?.trim_start_matches('[').trim_end_matches(']').trim();
    let rest = inner.strip_prefix("mcp_servers")?.trim_start().strip_prefix('.')?.trim_start();
    let (name, tail) = match rest.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"')?,
        None => rest.find('.').map(|at| rest.split_at(at)).unwrap_or((rest, "")),
    };
    let tail = tail.trim();
    (name.trim() == NAME && (tail.is_empty() || tail.starts_with('.'))).then_some(tail.is_empty())
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

/// Codex's file without our table and its subtables (`[mcp_servers.wisp-study.env]`); every other line as it was.
fn toml_without(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.split_inclusive('\n') {
        if is_header(line) { inside = ours(line).is_some() }
        if !inside { out.push_str(line) }
    }
    out
}

fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Codex's `config.toml` with our server put in at its end (`Some`) or taken out (`None`). The file is edited as text, so
/// its comments and order stay.
pub fn toml_with(text: &str, entry: Option<&Entry>) -> String {
    let mut out = toml_without(text);
    let Some(entry) = entry else { return out };
    if !out.is_empty() && !out.ends_with('\n') { out.push('\n') }
    if !out.trim().is_empty() && !out.ends_with("\n\n") { out.push('\n') }
    let args: Vec<String> = entry.args.iter().map(|arg| toml_string(arg)).collect();
    out.push_str(&format!("[mcp_servers.{NAME}]\ncommand = {}\nargs = [{}]\n", toml_string(&entry.command), args.join(", ")));
    if !entry.env.is_empty() {
        let env: Vec<String> = entry.env.iter().map(|(key, value)| format!("{key} = {}", toml_string(value))).collect();
        out.push_str(&format!("\n[mcp_servers.{NAME}.env]\n{}\n", env.join("\n")));
    }
    out
}

/// What our table in Codex's file starts: `command` and `args`, read as the lines write them.
fn toml_entry(text: &str) -> Option<(String, Vec<String>)> {
    let (mut main, mut found) = (false, false);
    let (mut command, mut args) = (String::new(), vec![]);
    for line in text.lines() {
        if is_header(line) {
            main = ours(line) == Some(true);
            found |= main;
            continue;
        }
        if !main { continue }
        let Some((key, value)) = line.split_once('=') else { continue };
        match key.trim() {
            "command" => command = unquote(value.trim()),
            "args" => args = value.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|arg| unquote(arg.trim())).filter(|arg| !arg.is_empty()).collect(),
            _ => {}
        }
    }
    found.then_some((command, args))
}

fn unquote(value: &str) -> String {
    if let Some(literal) = value.strip_prefix('\'') { return literal.trim_end_matches('\'').to_string() }
    let Some(basic) = value.strip_prefix('"') else { return value.to_string() };
    let basic = basic.strip_suffix('"').unwrap_or(basic);
    let mut out = String::new();
    let mut chars = basic.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// `client`'s file with our server put in or taken out, from the file as it is (`None`: there is none yet). Claude Code
/// is not written here (`claude_add`).
pub fn written(client: Client, text: Option<&str>, entry: Option<&Entry>) -> Result<String> {
    let text = text.unwrap_or("");
    match client {
        Client::ClaudeCode => bail!("Claude Code 的设置由它自己的命令写入。"),
        Client::Codex => Ok(toml_with(text, entry)),
        Client::Claude => json_with(text, entry, false),
        Client::WorkBuddy => json_with(text, entry, true),
    }
}

/// The arguments of `claude` that put our server in its user settings; `claude_remove` takes it out first.
pub fn claude_add(entry: &Entry) -> Vec<String> {
    vec!["mcp".into(), "add-json".into(), "--scope".into(), "user".into(), NAME.into(), entry.json(true).to_string()]
}

pub fn claude_remove() -> Vec<String> {
    vec!["mcp".into(), "remove".into(), "--scope".into(), "user".into(), NAME.into()]
}

/// Where `claude` may be: a program started from the Dock or the Start menu is not given the shell's PATH.
pub fn claude_places(home: &Path) -> Vec<PathBuf> {
    let exe = std::env::consts::EXE_SUFFIX;
    let mut places = vec![home.join(".local/bin").join(format!("claude{exe}")), home.join(".claude/local").join(format!("claude{exe}"))];
    if cfg!(windows) {
        if let Some(roaming) = dirs::config_dir() { places.push(roaming.join("npm").join("claude.cmd")) }
    } else {
        places.extend(["/opt/homebrew/bin/claude", "/usr/local/bin/claude"].map(PathBuf::from));
    }
    places
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry::new(Path::new("/Applications/Wisp Study.app/Contents/MacOS/wisp"), None)
    }

    #[test]
    fn a_json_file_gets_our_server_and_keeps_the_rest() {
        let before = r#"{"globalShortcut": "", "mcpServers": {"notion": {"command": "npx", "args": ["notion"]}}, "theme": "dark"}"#;
        let after = written(Client::Claude, Some(before), Some(&entry())).unwrap();
        let read: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(read["mcpServers"]["notion"]["command"], "npx");
        assert_eq!(read["theme"], "dark");
        assert_eq!(read["mcpServers"][NAME], json!({"command": "/Applications/Wisp Study.app/Contents/MacOS/wisp", "args": ["mcp"]}));
        assert_eq!(state(Client::Claude, Some(&after), &entry()), State::On);
        // WorkBuddy's file says the kind, and is made when there is none.
        let made = written(Client::WorkBuddy, None, Some(&entry())).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&made).unwrap()["mcpServers"][NAME]["type"], "stdio");
        assert_eq!(state(Client::WorkBuddy, Some(&made), &entry()), State::On);
        // Taken out again, the rest is as it was.
        let back = written(Client::Claude, Some(&after), None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&back).unwrap(), serde_json::from_str::<Value>(before).unwrap());
        assert_eq!(state(Client::Claude, Some(&back), &entry()), State::Off);
    }

    #[test]
    fn what_a_client_has_is_read_before_anything_is_written() {
        assert_eq!(state(Client::WorkBuddy, None, &entry()), State::Off);
        assert_eq!(state(Client::WorkBuddy, Some(""), &entry()), State::Off);
        // Another wisp, or the window's server over HTTP, under our name.
        let http = r#"{"mcpServers": {"wisp-study": {"type": "http", "url": "http://127.0.0.1:4878/mcp"}}}"#;
        assert_eq!(state(Client::ClaudeCode, Some(http), &entry()), State::Other);
        // A file that is not what it should be is said, and not written over.
        assert!(matches!(state(Client::Claude, Some("{ not json"), &entry()), State::Unreadable(_)));
        assert!(written(Client::Claude, Some("[1, 2]"), Some(&entry())).is_err());
        assert!(written(Client::WorkBuddy, Some(r#"{"mcpServers": []}"#), Some(&entry())).is_err());
        assert!(written(Client::ClaudeCode, None, Some(&entry())).is_err());
    }

    #[test]
    fn codex_keeps_its_comments_and_order() {
        let before = "# my settings\nmodel = \"gpt-6.2\"\n\n[mcp_servers.other]\ncommand = \"other\"\n\n[mcp_servers.wisp-study]\ncommand = \"/old/wisp\"\nargs = [\"mcp\"]\n\n[mcp_servers.wisp-study.env]\nWISP_STUDY_HOME = \"/x\"\n\n[profiles.fast]\nmodel = \"luna\" # quick\n";
        assert_eq!(state(Client::Codex, Some(before), &entry()), State::Other);
        let after = written(Client::Codex, Some(before), Some(&entry())).unwrap();
        assert!(after.starts_with("# my settings\nmodel = \"gpt-6.2\"\n\n[mcp_servers.other]\ncommand = \"other\"\n\n[profiles.fast]\nmodel = \"luna\" # quick\n"));
        assert!(after.ends_with("\n[mcp_servers.wisp-study]\ncommand = \"/Applications/Wisp Study.app/Contents/MacOS/wisp\"\nargs = [\"mcp\"]\n"));
        assert!(!after.contains("/old/wisp") && !after.contains("WISP_STUDY_HOME"));
        assert_eq!(state(Client::Codex, Some(&after), &entry()), State::On);
        let back = written(Client::Codex, Some(&after), None).unwrap();
        assert_eq!(state(Client::Codex, Some(&back), &entry()), State::Off);
        assert!(back.contains("[mcp_servers.other]") && back.contains("[profiles.fast]"));
        // A quoted name is ours too; a server whose name only begins like ours is not.
        let quoted = "[mcp_servers.\"wisp-study\"]\ncommand = \"/old\"\n[mcp_servers.wisp-study-old]\ncommand = \"keep\"\n";
        assert_eq!(toml_without(quoted), "[mcp_servers.wisp-study-old]\ncommand = \"keep\"\n");
        // A Windows path and a data folder of its own, escaped as TOML wants them.
        let windows = Entry::new(Path::new(r"C:\Program Files\Wisp Study\wisp.exe"), Some(Path::new(r"D:\study")));
        let text = toml_with("", Some(&windows));
        assert_eq!(text, "[mcp_servers.wisp-study]\ncommand = \"C:\\\\Program Files\\\\Wisp Study\\\\wisp.exe\"\nargs = [\"mcp\"]\n\n[mcp_servers.wisp-study.env]\nWISP_STUDY_HOME = \"D:\\\\study\"\n");
        assert_eq!(state(Client::Codex, Some(&text), &windows), State::On);
    }

    #[test]
    fn claude_code_is_told_by_its_own_command() {
        let add = claude_add(&entry());
        assert_eq!(&add[..5], ["mcp", "add-json", "--scope", "user", NAME]);
        assert_eq!(serde_json::from_str::<Value>(&add[5]).unwrap()["command"], "/Applications/Wisp Study.app/Contents/MacOS/wisp");
        let places = Places { home: "/Users/a".into(), config: "/Users/a/Library/Application Support".into(), codex_home: None };
        assert_eq!(places.file(Client::ClaudeCode), PathBuf::from("/Users/a/.claude.json"));
        assert_eq!(places.file(Client::Codex), PathBuf::from("/Users/a/.codex/config.toml"));
        assert_eq!(places.file(Client::Claude), PathBuf::from("/Users/a/Library/Application Support/Claude/claude_desktop_config.json"));
        assert_eq!(Places { codex_home: Some("/c".into()), ..places }.file(Client::Codex), PathBuf::from("/c/config.toml"));
    }
}
