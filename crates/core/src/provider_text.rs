//! A model service's settings read out of a text the person was given: an address and a key in a message, the lines of a
//! `.env`, a `curl` that works, a piece of JSON, or a key alone. Nothing is asked of any service and nothing is kept:
//! `read` says what the text holds, `Found::propose` what the form of 设置 › AI › 模型 would then hold and which service
//! it is of, and the person saves it or does not.
//!
//! What a text does not say is left unsaid (`Found::protocol` and the like are `None`), never made up. A key goes to an
//! address only where the text puts the two together: one named after a maker is not sent to the address of another.

use crate::ai::Protocol;
use crate::provider::{self, Preset, Provider, preset};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

/// The longest text looked at: a configuration is a few lines, and a document pasted by mistake is not read through.
const MOST: usize = 40_000;

/// How the text was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// Words of a person: an address and a key, with or without their labels.
    #[default]
    Words,
    /// Names given values, as in a `.env`.
    Env,
    Curl,
    Json,
}

/// What a text says of a model service. It holds an address or a key at the least.
#[derive(Clone, Default, PartialEq)]
pub struct Found {
    pub form: Form,
    /// The service known here it is of: by its address, by the name of its variable, or by the shape of its key.
    pub service: Option<&'static Preset>,
    /// The interface, where the text says (a path, a header, a name) or the address has one alone.
    pub protocol: Option<Protocol>,
    /// The address as this app wants it, without the path of an interface.
    pub address: Option<String>,
    pub key: Option<String>,
    pub model: Option<String>,
    /// `/v1` was put after a bare host.
    pub completed: bool,
    /// Other keys and addresses in the text, which are not used.
    pub more_keys: usize,
    pub more_addresses: usize,
}

/// Without the key: what is printed while debugging ends up in logs.
impl std::fmt::Debug for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Found").field("form", &self.form).field("service", &self.service.map(|s| s.key)).field("protocol", &self.protocol).field("address", &self.address).field("key", &self.key.as_ref().map(|_| "…")).field("model", &self.model).field("completed", &self.completed).field("more", &(self.more_keys, self.more_addresses)).finish()
    }
}

/// The field a text was pasted into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Address,
    Key,
    /// The name, the proxy, the box a model is added in.
    Other,
}

/// What the form would hold, for the person to look over.
#[derive(Clone, PartialEq)]
pub struct Proposal {
    /// The `Provider::id` of the service already in the settings it is of; `None` is one more.
    pub at: Option<String>,
    pub provider: Provider,
    /// The model named, for the box one is tested and added in.
    pub model: Option<String>,
}

// ---- what is said, before it is put together

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Key,
    Address,
    Model,
    Interface,
}

/// One thing the text says. `owner` is what it is said of: the front of a variable's name (`OPENAI` of `OPENAI_API_KEY`),
/// the object of a JSON it stands in. Things of one owner belong together.
struct Part {
    owner: String,
    maker: Option<&'static Preset>,
    kind: Kind,
    value: String,
}

impl Part {
    fn new(kind: Kind, value: impl Into<String>) -> Part {
        Part { owner: String::new(), maker: None, kind, value: value.into() }
    }
}

/// Names of the things a configuration names, the longer before those they end with.
const NAMES: [(&str, Kind); 25] = [
    ("x_goog_api_key", Kind::Key), ("x_api_key", Kind::Key), ("api_key", Kind::Key), ("apikey", Kind::Key), ("auth_token", Kind::Key), ("api_token", Kind::Key),
    ("api_base_url", Kind::Address), ("base_url", Kind::Address), ("baseurl", Kind::Address), ("base_uri", Kind::Address), ("api_base", Kind::Address), ("api_url", Kind::Address), ("api_host", Kind::Address), ("api_endpoint", Kind::Address), ("endpoint", Kind::Address),
    ("default_model", Kind::Model), ("model_name", Kind::Model), ("model_id", Kind::Model), ("model", Kind::Model),
    ("wire_api", Kind::Interface), ("api_type", Kind::Interface), ("api_format", Kind::Interface), ("protocol", Kind::Interface), ("interface", Kind::Interface), ("authorization", Kind::Key),
];

/// Names that say so only when they are the whole of it: `SOME_KEY` may be anything.
const WHOLE: [(&str, Kind); 7] = [("key", Kind::Key), ("token", Kind::Key), ("url", Kind::Address), ("base", Kind::Address), ("host", Kind::Address), ("address", Kind::Address), ("api", Kind::Interface)];

/// What a name (`OPENAI_BASE_URL`, `baseURL`, `x-api-key`) names, and what stands before it.
fn named(name: &str) -> Option<(String, Kind)> {
    let mut snake = String::new();
    let mut before = ' ';
    for c in name.trim().chars() {
        if c.is_ascii_uppercase() && before.is_ascii_lowercase() { snake.push('_') }
        snake.push(if matches!(c, '-' | ' ' | '.') { '_' } else { c.to_ascii_lowercase() });
        before = c;
    }
    if let Some((_, kind)) = WHOLE.iter().find(|(whole, _)| *whole == snake) { return Some((String::new(), *kind)) }
    NAMES.iter().find_map(|(ending, kind)| {
        let owner = snake.strip_suffix(ending)?;
        if !owner.is_empty() && !owner.ends_with('_') { return None }
        let owner = owner.trim_end_matches('_');
        Some((owner.strip_suffix("_api").or((owner != "api").then_some(owner)).unwrap_or("").to_string(), *kind))
    })
}

/// The service a variable is named after.
fn maker(owner: &str) -> Option<&'static Preset> {
    let key = owner.split('_').find_map(|word| Some(match word {
        "deepseek" => "deepseek",
        "moonshot" | "kimi" => "kimi",
        "zhipuai" | "zhipu" | "bigmodel" | "glm" => "glm",
        "anthropic" | "claude" => "claude",
        "openai" => "openai",
        "gemini" | "google" => "gemini",
        "ark" | "doubao" | "volcengine" => "ark",
        "typesafe" => "typesafe",
        "opencode" => "opencode-go",
        _ => return None,
    }))?;
    preset(key)
}

/// The service a key can only be of, by its shape. A plain `sk-…` is given out by many.
fn keyed(key: &str) -> Option<&'static Preset> {
    static GLM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{32}\.[0-9A-Za-z]{16}$").unwrap());
    let service = if key.starts_with("sk-ant-") { "claude" } else if key.starts_with("sk-proj-") || key.starts_with("sk-svcacct-") { "openai" } else if key.starts_with("AIza") { "gemini" } else if GLM.is_match(key) { "glm" } else { return None };
    preset(service)
}

/// What stands where a key is to be put in: a variable, `YOUR_API_KEY`, `sk-xxxx`.
fn stands_in(value: &str) -> bool {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(^|[-_])(your|my)[-_]?|x{4,}|\*{3}|\.{3}|…|•|api[-_]?key|placeholder|replace[-_]|change[-_]?me").unwrap());
    let body = value.rsplit(['-', '_']).next().unwrap_or(value);
    let one = body.chars().next().is_some_and(|first| body.len() > 1 && body.chars().all(|c| c == first));
    value.starts_with(['$', '<', '{', '%', '[']) || one || matches!(value.to_ascii_lowercase().as_str(), "none" | "null" | "undefined" | "todo") || WORDS.is_match(value)
}

/// A value given as the key: taken as it is, unless it only stands for one.
fn as_key(value: &str) -> Option<String> {
    static BEARER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^bearer\s+").unwrap());
    let value = BEARER.replace(value.trim(), "").trim().to_string();
    (value.len() >= 4 && value.chars().all(|c| c.is_ascii_graphic()) && !value.contains("://") && !stands_in(&value)).then_some(value)
}

fn as_model(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && value.len() <= 120 && value.chars().all(|c| c.is_ascii_graphic()) && !value.contains("://") && !value.starts_with(['$', '<', '{', '%'])).then(|| value.to_string())
}

fn as_interface(value: &str) -> Option<Protocol> {
    let value = value.to_ascii_lowercase();
    if value.contains("anthropic") || value.contains("claude") || value.contains("messages") { Some(Protocol::Anthropic) } else if value.contains("responses") { Some(Protocol::Responses) } else if value.contains("openai") || value.contains("chat") || value.contains("completions") { Some(Protocol::OpenAI) } else { None }
}

// ---- addresses

/// An address cut down to where its interfaces begin.
struct Cut {
    /// `https://host` or `https://host/path`, no slash at its end.
    base: String,
    host: String,
    path: String,
    /// The interface its path ended in.
    protocol: Option<Protocol>,
    /// The path of an interface was there, so what is left is exact.
    exact: bool,
}

/// Pages of a relay's website, which say where it is but are no part of its address.
const PAGES: [&str; 21] = ["usercenter", "register", "login", "signin", "signup", "sign-in", "sign-up", "console", "dashboard", "token", "tokens", "keys", "api-keys", "pricing", "topup", "panel", "docs", "doc", "home", "about", "index.html"];

fn cut(address: &str) -> Option<Cut> {
    let address = address.trim();
    let (scheme, rest) = address.split_once("://").unwrap_or(("https", address));
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") { return None }
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(localhost|\[[0-9a-f:]+\]|[a-z0-9_-]+(\.[a-z0-9_-]+)*\.[a-z0-9-]+|[a-z0-9_-]+:\d+)(:\d+)?$").unwrap());
    if !HOST.is_match(&host) { return None }
    let steps: Vec<&str> = path.split('/').filter(|step| !step.is_empty()).collect();
    let mut kept = steps.len();
    let (mut protocol, mut exact) = (None, false);
    for (i, step) in steps.iter().enumerate() {
        let found = match *step {
            "chat" if steps.get(i + 1) == Some(&"completions") => Some(Protocol::OpenAI),
            "completions" => Some(Protocol::OpenAI),
            "responses" => Some(Protocol::Responses),
            "messages" => Some(Protocol::Anthropic),
            "models" | "embeddings" | "images" | "audio" => None,
            _ => continue,
        };
        // Claude's interface begins at its `/v1`, the others after it.
        kept = if found == Some(Protocol::Anthropic) && i > 0 && steps[i - 1] == "v1" { i - 1 } else { i };
        (protocol, exact) = (found, true);
        break;
    }
    if !exact && steps.first().is_some_and(|first| PAGES.contains(&first.to_ascii_lowercase().as_str())) { kept = 0 }
    let path: String = steps[..kept].iter().map(|step| format!("/{step}")).collect();
    Some(Cut { base: format!("{scheme}://{host}{path}"), host, path, protocol, exact })
}

fn host_of(address: &str) -> &str {
    address.split("://").nth(1).unwrap_or(address).split('/').next().unwrap_or("")
}

/// The last two names of a host: whose it is, for the hosts of `PRESETS`.
fn domain(host: &str) -> String {
    let names: Vec<&str> = host.split(':').next().unwrap_or("").split('.').collect();
    names[names.len().saturating_sub(2)..].join(".")
}

/// The service an address is of. Stricter than `preset_of_address`, which reads settings the person wrote: what is
/// pasted may come from anyone, and `not-deepseek.com` is not DeepSeek.
fn service_of(cut: &Cut) -> Option<&'static Preset> {
    // The page a key is had from says which service it is, though nothing is asked there.
    if let Some(service) = provider::PRESETS.iter().find(|service| host_of(service.console) == cut.host && host_of(service.base_url) != cut.host && service.key != "opencode-go") { return Some(service) }
    let service = provider::preset_of_address(&cut.base)?;
    let own = domain(&cut.host);
    (own == domain(host_of(service.base_url)) || (service.key == "kimi" && own == "moonshot.ai")).then_some(service)
}

/// Whether two addresses are one place: the same but for a `/v1` or a slash, or both a service's own.
fn same_place(a: &str, b: &str) -> bool {
    let bare = |address: &str| { let address = address.trim().trim_end_matches('/'); address.strip_suffix("/v1").unwrap_or(address).to_string() };
    let service = |address: &str| provider::preset_of_address(address).filter(|service| service.at(address)).map(|service| service.key);
    bare(a) == bare(b) || (service(a).is_some() && service(a) == service(b))
}

/// Whether an address field holds nothing yet: a service set up by hand starts at `https://`.
pub fn is_blank(address: &str) -> bool {
    matches!(address.trim().trim_end_matches('/'), "" | "http:" | "https:")
}

// ---- reading

/// What a text says of a model service, or `None` when it says neither an address nor a key.
pub fn read(text: &str) -> Option<Found> {
    if text.len() > MOST { return None }
    let text = plain(text);
    let (form, parts) = if let Some((mut parts, rest)) = curl(&text) {
        // A command that says `$KEY`, with the key in the words around it.
        if !parts.iter().any(|part| part.kind == Kind::Key) { parts.extend(loose(&rest).1.into_iter().filter(|part| part.kind == Kind::Key)) }
        (Form::Curl, parts)
    } else if let Some(parts) = json(&text) {
        (Form::Json, parts)
    } else {
        loose(&text)
    };
    settle(form, parts)
}

/// Full-width letters and marks as their plain ones, curly quotes straight, and nothing that cannot be seen.
fn plain(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\r')).map(|c| match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        '\u{3000}' | '\u{a0}' => ' ',
        '“' | '”' => '"',
        '‘' | '’' => '\'',
        '、' => ',',
        _ => c,
    }).collect()
}

/// A text without a form of its own: names given values first, then what stands in the words left over.
fn loose(text: &str) -> (Form, Vec<Part>) {
    let (mut parts, rest, env) = pairs(text);
    // A name is a surer word than a place in a sentence.
    let named: Vec<Kind> = parts.iter().map(|part| part.kind).collect();
    parts.extend(words(&rest).into_iter().filter(|part| part.kind == Kind::Key || !named.contains(&part.kind)));
    (if env { Form::Env } else { Form::Words }, parts)
}

/// The names of a text that are given values (`export NAME="value"`, `$env:NAME=…`, `name: value`), the text without
/// them, and whether they are written as variables are.
fn pairs(text: &str) -> (Vec<Part>, String, bool) {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?:^|[\s;,{(`])(?:\$env:)?["']?([A-Za-z_][A-Za-z0-9_.\-]*)["']?\s*([:=])\s*(?:"([^"]*)"|'([^']*)'|((?:(?i:bearer)\s+)?[^\s"',;`]+))"#).unwrap());
    static REMARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:#|//)\s*(?:export\s+)?[A-Za-z_][A-Za-z0-9_]*\s*=").unwrap());
    let (mut parts, mut rest, mut env) = (vec![], String::new(), false);
    for line in text.lines() {
        // A variable commented out is not set.
        if REMARK.is_match(line) { continue }
        let (mut from, mut assigned) = (0, false);
        let mut left = String::new();
        for pair in PAIR.captures_iter(line) {
            let (whole, name, equals) = (pair.get(0).unwrap(), &pair[1], &pair[2] == "=");
            let value = pair.get(3).or(pair.get(4)).or(pair.get(5)).map_or("", |value| value.as_str());
            let known = named(name);
            // `https://…` in a sentence reads as a name with a value; it is an address.
            if known.is_none() && !equals { continue }
            assigned |= equals;
            left.push_str(&line[from..whole.start()]);
            left.push(' ');
            from = whole.end();
            let Some((owner, kind)) = known else { continue };
            env |= equals && name.contains('_');
            if let Some(part) = part_of(owner, kind, value) { parts.push(part) }
        }
        let end = &line[from..];
        left.push_str(if assigned { end.split(" #").next().unwrap_or("") } else { end });
        rest.push_str(&left);
        rest.push('\n');
    }
    (parts, rest, env)
}

/// A named value as a part, when it is one: an address that is an address, a key that is no stand-in.
fn part_of(owner: String, kind: Kind, value: &str) -> Option<Part> {
    let value = match kind {
        Kind::Key => as_key(value)?,
        Kind::Address => { cut(value)?; value.trim().to_string() }
        Kind::Model => as_model(value)?,
        Kind::Interface => { as_interface(value)?; value.to_string() }
    };
    Some(Part { maker: maker(&owner), owner, kind, value })
}

/// What a piece of JSON says, each object of it an owner of its own.
fn json(text: &str) -> Option<Vec<Part>> {
    let piece = text.get(text.find('{')?..=text.rfind('}')?)?;
    let value: Value = serde_json::from_str(piece).ok()?;
    fn walk(value: &Value, path: &str, parts: &mut Vec<Part>) {
        match value {
            Value::Object(fields) => for (name, value) in fields {
                match (value, named(name)) {
                    (Value::String(value), Some((owner, kind))) => parts.extend(part_of(owner, kind, value).map(|part| Part { owner: format!("{path}/{}", part.owner), maker: part.maker.or_else(|| maker(&path.replace('/', "_").to_lowercase())), ..part })),
                    // A list of one model is that model.
                    (Value::Array(models), _) if name == "models" && models.len() == 1 && models[0].is_string() => parts.extend(models[0].as_str().and_then(as_model).map(|model| Part { owner: format!("{path}/"), ..Part::new(Kind::Model, model) })),
                    _ => walk(value, &format!("{path}/{name}"), parts),
                }
            },
            Value::Array(items) => items.iter().enumerate().for_each(|(i, item)| walk(item, &format!("{path}/{i}"), parts)),
            _ => {}
        }
    }
    let mut parts = vec![];
    walk(&value, "", &mut parts);
    parts.iter().any(|part| matches!(part.kind, Kind::Key | Kind::Address)).then_some(parts)
}

/// What a `curl` says, and the text around it.
fn curl(text: &str) -> Option<(Vec<Part>, String)> {
    static CURL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|[\s`$;|&(])curl(?:\.exe)?\s").unwrap());
    static MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\\?["']model\\?["']\s*:\s*\\?["']([^"'\\]+)"#).unwrap());
    static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?").unwrap());
    static SET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*(?:export\s+|set\s+)?([A-Za-z_][A-Za-z0-9_]*)=["']?([^\s"';]+)"#).unwrap());
    let start = CURL.find(text)?;
    let (tokens, after) = shell_words(&text[start.end()..]);
    // Variables set before the command are what it says.
    let set: Vec<(String, String)> = SET.captures_iter(&text[..start.start()]).map(|set| (set[1].to_string(), set[2].to_string())).collect();
    let said = |token: &str| VARIABLE.replace_all(token, |name: &regex::Captures| set.iter().rev().find(|(set, _)| *set == name[1]).map_or_else(|| name[0].to_string(), |(_, value)| value.clone())).into_owned();

    let (mut address, mut key, mut model, mut claude) = (None::<String>, None, None, false);
    let mut header = |header: &str| {
        let Some((name, value)) = header.split_once(':') else { return };
        let name = name.trim().to_ascii_lowercase();
        claude |= name == "anthropic-version" || name == "x-api-key";
        if matches!(name.as_str(), "authorization" | "x-api-key" | "api-key" | "x-goog-api-key") && key.is_none() { key = as_key(value) }
    };
    let mut data = |data: &str| if model.is_none() { model = MODEL.captures(data).and_then(|model| as_model(&model[1])) };
    let mut tokens = tokens.iter().map(|token| said(token));
    while let Some(token) = tokens.next() {
        if let Some(long) = token.strip_prefix("--") {
            let (name, value) = long.split_once('=').map_or((long, None), |(name, value)| (name, Some(value.to_string())));
            match name {
                "header" => header(&value.or_else(|| tokens.next()).unwrap_or_default()),
                "json" => data(&value.or_else(|| tokens.next()).unwrap_or_default()),
                name if name.starts_with("data") => data(&value.or_else(|| tokens.next()).unwrap_or_default()),
                "url" => address = value.or_else(|| tokens.next()),
                // Another value that may look like an address: a proxy, above all.
                "proxy" | "request" | "output" | "max-time" | "connect-timeout" | "user-agent" | "user" | "referer" | "cookie" | "retry" | "form" | "cacert" | "cert" | "resolve" | "write-out" | "preproxy" | "noproxy" if value.is_none() => { tokens.next(); }
                _ => {}
            }
        } else if let Some(short) = token.strip_prefix('-').filter(|short| !short.is_empty()) {
            let (option, value) = short.split_at(short.chars().next().map_or(0, char::len_utf8));
            let value = (!value.is_empty()).then(|| value.to_string());
            match option {
                "H" => header(&value.or_else(|| tokens.next()).unwrap_or_default()),
                "d" => data(&value.or_else(|| tokens.next()).unwrap_or_default()),
                "X" | "x" | "o" | "m" | "A" | "u" | "e" | "b" | "c" | "F" | "w" | "T" | "E" | "K" | "r" if value.is_none() => { tokens.next(); }
                _ => {}
            }
        } else if address.is_none() && cut(&token).is_some() {
            address = Some(token);
        }
    }
    let address = address.filter(|address| cut(address).is_some())?;
    // Gemini's own interface has the key in the address, and the model in the path.
    let query = address.split_once('?').map_or("", |(_, query)| query);
    if key.is_none() { key = query.split('&').filter_map(|pair| pair.split_once('=')).find(|(name, _)| matches!(*name, "key" | "api_key")).and_then(|(_, value)| as_key(value)) }
    if model.is_none() { model = address.split_once("/models/").and_then(|(_, rest)| rest.split([':', '/', '?']).next()).and_then(as_model) }
    let mut parts = vec![];
    let protocol = cut(&address).and_then(|cut| cut.protocol).or(claude.then_some(Protocol::Anthropic));
    parts.push(Part::new(Kind::Address, address));
    parts.extend(key.map(|key| Part::new(Kind::Key, key)));
    parts.extend(model.map(|model| Part::new(Kind::Model, model)));
    if protocol == Some(Protocol::Anthropic) { parts.push(Part::new(Kind::Interface, "anthropic")) }
    Some((parts, format!("{}\n{after}", &text[..start.start()])))
}

/// The words of a command as a shell reads them, to its end, and what follows. Lines go on after `\` (or `^`, or a
/// backquote, as Windows' shells have it), and where the next begins with an option though the mark was lost.
fn shell_words(text: &str) -> (Vec<String>, &str) {
    let (mut words, mut word, mut open) = (vec![], String::new(), false);
    let mut chars = text.char_indices().peekable();
    let mut end = text.len();
    while let Some((at, c)) = chars.next() {
        match c {
            '\'' | '"' => {
                open = true;
                // `$'…'`
                if word == "$" { word.clear() }
                while let Some((_, inner)) = chars.next() {
                    if inner == c { break }
                    match chars.peek() {
                        Some(&(_, next)) if inner == '\\' && c == '"' && matches!(next, '"' | '\\' | '$' | '`') => { word.push(next); chars.next(); }
                        _ => word.push(inner),
                    }
                }
            }
            '\\' | '^' | '`' if text[at + 1..].starts_with(char::is_whitespace) => {
                let line = text[at + 1..].len() - text[at + 1..].trim_start_matches(' ').len();
                for _ in 0..line { chars.next(); }
                if chars.peek().is_some_and(|(_, next)| *next == '\n') { chars.next(); }
                if open || !word.is_empty() { words.push(std::mem::take(&mut word)) }
                open = false;
            }
            '\\' => if let Some((_, next)) = chars.next() { word.push(next) },
            '\n' if !text[at..].trim_start().starts_with('-') => { end = at; break }
            ';' | '|' | '`' => { end = at; break }
            c if c.is_whitespace() => {
                if open || !word.is_empty() { words.push(std::mem::take(&mut word)) }
                open = false;
            }
            c => word.push(c),
        }
    }
    if open || !word.is_empty() { words.push(word) }
    (words, &text[end..])
}

/// What stands in the words of a person: addresses, keys and model names, each known by its shape and by the words
/// before it (地址, 密钥, Key, 模型).
fn words(text: &str) -> Vec<Part> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9!#$%&*+\-./:=?@\\^_~]+").unwrap());
    static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-{3,}|_{3,}|={3,}").unwrap());
    let (mut addresses, mut keys, mut models): (Vec<(i32, String)>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
    // `address----key`, as accounts are handed over: a run of dashes is between two things, in neither.
    let text = &*RULE.replace_all(text, " ");
    let mut from = 0;
    for found in WORD.find_iter(text) {
        let mut label = text[from..found.start()].to_lowercase();
        let mut word = found.as_str();
        // `url:https://…`, `key=sk-…`: the front of the word is its label.
        let split = word.find("://").map_or_else(|| word.find([':', '=']).filter(|at| word[..*at].chars().all(|c| c.is_ascii_alphabetic() || matches!(c, '_' | '-'))).map(|at| at + 1), |at| Some(word[..at].rfind(|c: char| !c.is_ascii_alphabetic()).map_or(0, |at| at + 1)));
        if let Some(at) = split.filter(|at| *at > 0) {
            label.push_str(&word[..at].to_lowercase());
            word = &word[at..];
        }
        let word = word.trim_matches(['.', ',', ':', '?', '!', '*', '&', '+', '=']);
        if word.is_empty() { continue }
        let said = labelled(&label);
        if word.contains("://") || (!word.contains('@') && host_like(word, said == Some(Kind::Address))) {
            let Some(cut) = cut(word) else { continue };
            let address = if word.contains("://") { word.to_string() } else { format!("https://{word}") };
            // A relay's message may give its website, its documentation and its address; the address is the one said to be.
            let site = ["官网", "网站", "主页", "文档", "教程", "后台", "控制台", "充值", "购买", "注册", "查询", "docs", "website", "console"].iter().any(|word| label.contains(word));
            let score = i32::from(cut.exact) * 4 + i32::from(said == Some(Kind::Address)) * 2 + i32::from(cut.path.contains("/v1") || cut.path.contains("/api") || cut.path.contains("anthropic")) * 2 + i32::from(cut.host.starts_with("api.")) - i32::from(site) * 4;
            addresses.push((score, address));
        } else if said == Some(Kind::Model) && as_model(word).is_some() && !key_like(word, false) {
            models.push(word.to_string());
        } else if model_like(word) {
            models.push(word.to_string());
        } else if key_like(word, said == Some(Kind::Key)) && !stands_in(word) {
            keys.push(word.to_string());
        } else {
            // A word of the sentence: part of the label of what comes next.
            continue;
        }
        from = found.end();
    }
    // The best address first; of equals, the one that came first.
    addresses.sort_by_key(|(score, _)| -score);
    let mut parts: Vec<Part> = addresses.into_iter().map(|(_, address)| Part::new(Kind::Address, address)).chain(keys.into_iter().map(|key| Part::new(Kind::Key, key))).collect();
    // A list of the models a relay has is not a choice of one.
    models.sort();
    models.dedup();
    if models.len() == 1 { parts.extend(models.pop().map(|model| Part::new(Kind::Model, model))) }
    parts
}

/// What the words before a value say it is, by the last of them that says.
fn labelled(label: &str) -> Option<Kind> {
    const SAYS: [(&str, Kind); 16] = [("密钥", Kind::Key), ("秘钥", Kind::Key), ("令牌", Kind::Key), ("key", Kind::Key), ("token", Kind::Key), ("地址", Kind::Address), ("接口", Kind::Address), ("域名", Kind::Address), ("网址", Kind::Address), ("链接", Kind::Address), ("url", Kind::Address), ("base", Kind::Address), ("endpoint", Kind::Address), ("host", Kind::Address), ("模型", Kind::Model), ("model", Kind::Model)];
    SAYS.iter().filter_map(|(word, kind)| label.rfind(word).map(|at| (at, *kind))).max_by_key(|(at, _)| *at).map(|(_, kind)| kind)
}

/// A host written without `https://`: said to be the address, or one that cannot be read as anything else.
fn host_like(word: &str, said: bool) -> bool {
    static HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:localhost|\d{1,3}(?:\.\d{1,3}){3}|(?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,})(?::\d+)?(?:/\S*)?$").unwrap());
    HOST.is_match(word) && (said || word.starts_with("api.") || word.contains("/v1"))
}

fn model_like(word: &str) -> bool {
    const FAMILIES: [&str; 19] = ["claude-", "gpt-", "gemini-", "deepseek-", "kimi-", "moonshot-", "glm-", "qwen", "doubao-", "grok-", "llama-", "mistral-", "minimax-", "hunyuan-", "ernie-", "step-", "gemma-", "mimo-", "jev-"];
    let name = word.rsplit('/').next().unwrap_or(word).to_ascii_lowercase();
    FAMILIES.iter().any(|family| name.starts_with(family)) && (name.starts_with("deepseek-") || name.contains(|c: char| c.is_ascii_digit()))
}

/// Whether a word can be a key: one with the front of a key, one said to be, or a long run no word is.
fn key_like(word: &str, said: bool) -> bool {
    const FRONTS: [&str; 12] = ["sk-", "sk_", "AIza", "ak-", "ark-", "tp-", "gsk_", "xai-", "nvapi-", "hf_", "cr_", "eyJ"];
    if !word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '=')) { return false }
    let digits = word.contains(|c: char| c.is_ascii_digit());
    if FRONTS.iter().any(|front| word.starts_with(front)) { return word.len() >= 10 }
    if said { return (word.len() >= 8 && digits) || word.len() >= 24 }
    word.len() >= 24 && digits && word.contains(|c: char| c.is_ascii_alphabetic()) && !word.contains('/') && word.matches('.').count() <= 1
}

/// The parts put together: the owner that says the most, what the text says once and nobody else claims, and the
/// service it all is of.
fn settle(form: Form, parts: Vec<Part>) -> Option<Found> {
    let of = |owner: &str, kind: Kind| parts.iter().find(|part| part.owner == owner && part.kind == kind);
    let said = |owner: &str| 2 * i32::from(of(owner, Kind::Key).is_some()) + i32::from(of(owner, Kind::Address).is_some());
    let mut chosen = parts.first()?;
    for part in &parts { if said(&part.owner) > said(&chosen.owner) { chosen = part } }
    if said(&chosen.owner) == 0 { return None }
    let distinct = |kind: Kind| { let mut values: Vec<&str> = parts.iter().filter(|part| part.kind == kind).map(|part| part.value.as_str()).collect(); values.sort(); values.dedup(); values.len() };
    let claims = |kind: Kind| of(&chosen.owner, kind).or_else(|| {
        // Said once, and not beside a key or an address of its own kind that is another maker's.
        let only = parts.iter().find(|part| part.kind == kind).filter(|_| distinct(kind) == 1)?;
        let others = only.maker.is_some() && chosen.maker.is_some() && only.maker != chosen.maker;
        (!others && (kind != Kind::Model || of(&only.owner, Kind::Key).is_none())).then_some(only)
    });
    let (key, address, model) = (claims(Kind::Key).map(|part| part.value.clone()), claims(Kind::Address), claims(Kind::Model).map(|part| part.value.clone()));
    let maker = chosen.maker.or(address.and_then(|part| part.maker));
    let stated = claims(Kind::Interface).and_then(|part| as_interface(&part.value));
    let (more_keys, more_addresses) = (distinct(Kind::Key).saturating_sub(1), distinct(Kind::Address).saturating_sub(1));
    let mut found = Found { form, key, model, more_keys, more_addresses, ..Default::default() };
    let shape = found.key.as_deref().and_then(keyed);
    let Some(cut) = address.and_then(|part| cut(&part.value)) else {
        found.service = maker.or(shape);
        found.protocol = stated.filter(|protocol| found.service.is_none_or(|service| service.base(*protocol).is_some()));
        return Some(found);
    };
    let in_path = cut.path.split('/').any(|step| step == "anthropic" || step == "claude").then_some(Protocol::Anthropic);
    let is = |key: &str| maker.is_some_and(|maker| maker.key == key);
    let stated = cut.protocol.or(stated).or(is("claude").then_some(Protocol::Anthropic));
    if let Some(service) = service_of(&cut) {
        found.service = Some(service);
        let stated = stated.filter(|protocol| service.base(*protocol).is_some());
        let own_host = [Protocol::Anthropic, Protocol::OpenAI, Protocol::Responses].iter().any(|protocol| service.base(*protocol).is_some_and(|base| host_of(base) == cut.host));
        // Its own address, or its host with nothing that says another: the address of the interface as the service gives it.
        let own = service.at(&cut.base);
        if own || (own_host && (cut.path.is_empty() || cut.path == "/v1" || service.key == "gemini")) || (!own_host && host_of(service.console) == cut.host) {
            let at = |protocol: Protocol| service.base(protocol) == Some(cut.base.as_str());
            let one = if own && !at(service.protocol) { [Protocol::OpenAI, Protocol::Anthropic, Protocol::Responses].into_iter().find(|protocol| at(*protocol)) } else { None };
            found.protocol = stated.or(one);
            found.address = service.base(found.protocol.unwrap_or(service.protocol)).map(str::to_string);
            return Some(found);
        }
        // A plan's address, or its house abroad: another place of the same service.
        found.protocol = stated.or(in_path);
    } else {
        found.protocol = stated.or(in_path).or(is("openai").then_some(Protocol::OpenAI)).or(shape.filter(|service| service.key == "claude").map(|_| Protocol::Anthropic));
    }
    let base = cut.base;
    found.completed = !cut.exact && cut.path.is_empty() && found.protocol != Some(Protocol::Anthropic);
    found.address = Some(if found.protocol == Some(Protocol::Anthropic) { base.strip_suffix("/v1").unwrap_or(&base).to_string() } else if found.completed { format!("{base}/v1") } else { base });
    Some(found)
}

// ---- into the form

/// What a text pasted into a field of the form says beyond what the field holds, or `None` when it is only the field's
/// own words: a key pasted where the key goes, an address where the address goes, and all that is no configuration.
pub fn pasted_into(field: Field, text: &str, shown: Option<&Provider>) -> Option<Found> {
    let found = read(text)?;
    let whole = found.key.is_some() && found.address.is_some();
    let word = !text.trim().contains(char::is_whitespace);
    let more = match field {
        _ if whole || found.form == Form::Curl => true,
        Field::Address if found.key.is_none() => {
            // An address alone is left as written, but for the path of an interface, which this app puts there itself.
            let pasted = plain(text);
            !word || cut(&pasted).is_some_and(|cut| cut.exact) || found.form != Form::Words
        }
        Field::Address => true,
        Field::Key if found.address.is_some() => true,
        Field::Key if found.key.as_deref() == Some(text.trim()) => {
            // A key that can only be one service's, in the form of another: it is not to go there.
            let here = shown.and_then(|shown| if is_blank(&shown.base_url) { None } else { Some(provider::preset_of_address(&shown.base_url)) });
            match (found.service, here) { (Some(of), Some(Some(here))) => of.key != here.key, (Some(_), None) => true, _ => false }
        }
        Field::Key => true,
        Field::Other => matches!(found.form, Form::Env | Form::Json),
    };
    more.then_some(found)
}

impl Found {
    /// What the form would hold with this in it, of which service of the settings. `shown` is the one on show, first
    /// asked whether it is that one; `here` says the text was pasted into its form, so what names no service is its.
    pub fn propose(&self, providers: &[Provider], shown: Option<&Provider>, here: bool) -> Proposal {
        let address = self.address.clone().or(self.service.map(|service| service.base_url.to_string()));
        let one_of = |fits: &dyn Fn(&Provider) -> bool| shown.filter(|shown| fits(shown)).or_else(|| providers.iter().find(|provider| fits(provider))).cloned();
        let at = match (self.service, &address) {
            (Some(service), Some(address)) => {
                let same = |provider: &Provider| if is_blank(&provider.base_url) { provider.preset == service.key } else { provider::preset_of_address(&provider.base_url) == Some(service) };
                // One with a key at another place of the service (a plan paid by the month) is another account.
                one_of(&|provider| same(provider) && same_place(&provider.base_url, address)).or_else(|| one_of(&|provider| same(provider) && provider.api_key.trim().is_empty()))
            }
            (None, Some(address)) => one_of(&|provider| !is_blank(&provider.base_url) && same_place(&provider.base_url, address)).or_else(|| shown.filter(|shown| shown.preset.is_empty() && is_blank(&shown.base_url) && shown.api_key.trim().is_empty()).cloned()),
            _ => shown.filter(|_| here).cloned(),
        };
        let known = at.is_some();
        let mut provider = at.unwrap_or_else(|| self.service.map_or_else(|| Provider { base_url: "https://".into(), ..Default::default() }, Provider::from_preset));
        // A key alone leaves the address of a service already there as it is.
        if let Some(address) = address.filter(|_| self.address.is_some() || is_blank(&provider.base_url)) {
            // So does an address that says no interface, when it is the one already there.
            if self.protocol.is_some() || !known || !same_place(&provider.base_url, &address) {
                provider.protocol = self.protocol.or(self.service.map(|service| service.protocol)).unwrap_or(Protocol::OpenAI);
                provider.base_url = address;
            }
        }
        if let Some(key) = &self.key { provider.api_key = key.clone() }
        // A service on show that is not in the settings yet has no id: it stays one more.
        Proposal { at: Some(provider.id.clone()).filter(|id| known && !id.is_empty()), provider, model: self.model.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Protocol::{Anthropic, OpenAI, Responses};

    const KEY: &str = "sk-demo0Abc1Def2Ghi3Jkl4Mno5";

    /// What was read: service, interface, address, key, model.
    fn said(text: &str) -> (Option<&'static str>, Option<Protocol>, Option<String>, Option<String>, Option<String>) {
        let found = read(text).unwrap_or_else(|| panic!("nothing in {text}"));
        (found.service.map(|service| service.key), found.protocol, found.address, found.key, found.model)
    }

    fn some(text: &str) -> Option<String> { Some(text.to_string()) }

    #[test]
    fn an_address_and_a_key_in_any_order() {
        for text in [
            "https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "sk-demo0Abc1Def2Ghi3Jkl4Mno5\nhttps://relay.example/v1/",
            "https://relay.example/v1,sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "https://relay.example/v1----sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "地址：https://relay.example/v1 密钥：sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "地址：https://relay.example/v1，密钥：sk-demo0Abc1Def2Ghi3Jkl4Mno5。",
            "接口地址https://relay.example/v1；令牌sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "API Key: sk-demo0Abc1Def2Ghi3Jkl4Mno5\nBase URL: https://relay.example/v1",
            "url:https://relay.example/v1,key:sk-demo0Abc1Def2Ghi3Jkl4Mno5",
            "密钥\nsk-demo0Abc1Def2Ghi3Jkl4Mno5\n地址\nrelay.example/v1",
            "ｈｔｔｐｓ：／／relay.example／ｖ１　ｓｋ－demo0Abc1Def2Ghi3Jkl4Mno5",
            "“https://relay.example/v1”、“sk-demo0Abc1Def2Ghi3Jkl4Mno5”",
            "您好，接口是 https://relay.example/v1/chat/completions?from=wx#top ，Key 是 sk-demo0Abc1Def2Ghi3Jkl4Mno5 ，请妥善保管",
        ] {
            let (service, _, address, key, model) = said(text);
            assert_eq!((service, address, key, model), (None, some("https://relay.example/v1"), some(KEY), None), "{text}");
        }
        // The interface is said by a path alone, and by nothing here.
        assert_eq!(said("https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5").1, None);
        assert_eq!(said("https://relay.example/v1/responses sk-demo0Abc1Def2Ghi3Jkl4Mno5").1, Some(Responses));
        // Keys without a front are known by what is said before them; a model by its name.
        assert_eq!(said("https://relay.example/v1 密钥 abc12345 模型 my-model"), (None, None, some("https://relay.example/v1"), some("abc12345"), some("my-model")));
        assert_eq!(said("https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5 claude-haiku-5-5-20261001").4, some("claude-haiku-5-5-20261001"));
        // All the models a relay has are no choice of one.
        for says in ["支持", "模型："] { assert_eq!(said(&format!("https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5 {says} gpt-6.2-sol、claude-haiku-5-5")).4, None) }
    }

    #[test]
    fn a_host_is_completed_and_a_website_is_told_from_the_address() {
        let bare = read("https://relay.example sk-demo0Abc1Def2Ghi3Jkl4Mno5").unwrap();
        assert_eq!((bare.address.as_deref(), bare.completed), (Some("https://relay.example/v1"), true));
        // Its Claude interface begins at the host.
        let claude = read("https://relay.example/v1 sk-ant-demo0Abc1Def2Ghi3").unwrap();
        assert_eq!((claude.address.as_deref(), claude.protocol, claude.completed), (Some("https://relay.example"), Some(Anthropic), false));
        assert_eq!(said("https://relay.example/register?aff=Zz9 sk-demo0Abc1Def2Ghi3Jkl4Mno5").2, some("https://relay.example/v1"));
        let two = read("官网 https://www.relay.example 接口地址 https://api.relay.example/v1 密钥 sk-demo0Abc1Def2Ghi3Jkl4Mno5").unwrap();
        assert_eq!((two.address.as_deref(), two.more_addresses), (Some("https://api.relay.example/v1"), 1));
        assert_eq!(said("http://127.0.0.1:8787/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5").2, some("http://127.0.0.1:8787/v1"));
    }

    #[test]
    fn an_env_file() {
        let relay = |protocol, address: &str| (None, Some(protocol), some(address), some(KEY), None);
        assert_eq!(said("OPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nOPENAI_BASE_URL=https://relay.example/v1"), relay(OpenAI, "https://relay.example/v1"));
        assert_eq!(said("export OPENAI_API_BASE=\"https://relay.example\"\nexport OPENAI_API_KEY='sk-demo0Abc1Def2Ghi3Jkl4Mno5' # mine"), relay(OpenAI, "https://relay.example/v1"));
        assert_eq!(said("export ANTHROPIC_BASE_URL=https://relay.example/v1/; export ANTHROPIC_AUTH_TOKEN=sk-demo0Abc1Def2Ghi3Jkl4Mno5"), relay(Anthropic, "https://relay.example"));
        assert_eq!(said("$env:ANTHROPIC_API_KEY=\"sk-demo0Abc1Def2Ghi3Jkl4Mno5\"\n$env:ANTHROPIC_BASE_URL=\"https://relay.example\""), relay(Anthropic, "https://relay.example"));
        assert_eq!(said("RELAY_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nRELAY_BASE_URL=https://relay.example/v1\nRELAY_MODEL=big-model"), (None, None, some("https://relay.example/v1"), some(KEY), some("big-model")));
        // Named after a service known here, with its address and without.
        assert_eq!(said("DEEPSEEK_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5"), (Some("deepseek"), None, None, some(KEY), None));
        assert_eq!(said("OPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nOPENAI_BASE_URL=https://api.deepseek.com/v1\nOPENAI_MODEL=deepseek-v4-pro"), (Some("deepseek"), None, some("https://api.deepseek.com"), some(KEY), some("deepseek-v4-pro")));
        assert_eq!(said("ANTHROPIC_BASE_URL=https://api.moonshot.cn/anthropic\nANTHROPIC_AUTH_TOKEN=sk-demo0Abc1Def2Ghi3Jkl4Mno5"), (Some("kimi"), Some(Anthropic), some("https://api.moonshot.cn/anthropic"), some(KEY), None));
        // A proxy is no address, a variable commented out is not set, and an empty one says nothing.
        assert_eq!(said("HTTPS_PROXY=http://127.0.0.1:7890\n# OPENAI_API_KEY=sk-old0Abc1Def2Ghi3Jkl4\nOPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nOPENAI_BASE_URL="), (Some("openai"), None, None, some(KEY), None));
    }

    #[test]
    fn a_key_is_not_put_with_the_address_of_another_maker() {
        // Two whole ones: the first, and the other said to be there.
        let two = read("OPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nOPENAI_BASE_URL=https://a.example/v1\nANTHROPIC_API_KEY=sk-ant-other0Abc1Def2\nANTHROPIC_BASE_URL=https://b.example").unwrap();
        assert_eq!((two.address.as_deref(), two.key.as_deref(), two.more_keys, two.more_addresses), (Some("https://a.example/v1"), Some(KEY), 1, 1));
        let apart = read("OPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5\nANTHROPIC_BASE_URL=https://b.example").unwrap();
        assert_eq!((apart.service.map(|s| s.key), apart.address), (Some("openai"), None));
        let keys = read("https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5 sk-second0Abc1Def2Ghi3").unwrap();
        assert_eq!((keys.key.as_deref(), keys.more_keys), (Some(KEY), 1));
        // The same key twice is one.
        assert_eq!(read("sk-demo0Abc1Def2Ghi3Jkl4Mno5 sk-demo0Abc1Def2Ghi3Jkl4Mno5").unwrap().more_keys, 0);
    }

    #[test]
    fn a_curl() {
        let chat = "curl https://relay.example/v1/chat/completions \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5\" \\\n  -d '{\n    \"model\": \"gpt-6.2-sol\",\n    \"messages\": [{\"role\": \"user\", \"content\": \"it is; a | test\"}]\n  }'";
        let whole = (None, Some(OpenAI), some("https://relay.example/v1"), some(KEY), some("gpt-6.2-sol"));
        assert_eq!(said(chat), whole);
        // On one line, with the marks of the line ends lost, with curly quotes, and as Windows writes it.
        assert_eq!(said(&chat.replace("\\\n", "")), whole);
        assert_eq!(said(&chat.replace("\\\n", "\n")), whole);
        assert_eq!(said(&chat.replace("\\\n", "\\  \n")), whole);
        assert_eq!(said(&chat.replacen('"', "“", 1).replacen('"', "”", 1)), whole);
        assert_eq!(said("curl.exe -X POST \"https://relay.example/v1/chat/completions\" ^\n -H \"Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5\" ^\n -d \"{\\\"model\\\": \\\"gpt-6.2-sol\\\"}\""), whole);
        assert_eq!(said("先试一下：\n```\ncurl --location --request POST 'https://relay.example/v1/chat/completions?x=1' --header 'Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5' --data-raw '{\"model\":\"gpt-6.2-sol\"}'\n```\n能通就行"), whole);
        // No `/v1` in a path that works is none to add.
        assert_eq!(said("curl -s https://relay.example/chat/completions -H 'Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5'").2, some("https://relay.example"));
        let claude = "curl https://relay.example/v1/messages -H 'x-api-key: sk-demo0Abc1Def2Ghi3Jkl4Mno5' -H 'anthropic-version: 2026-10-21' --json '{\"model\":\"claude-haiku-5-5\"}'";
        assert_eq!(said(claude), (None, Some(Anthropic), some("https://relay.example"), some(KEY), some("claude-haiku-5-5")));
        assert_eq!(said(&claude.replace("/v1/messages", "/gate")).1, Some(Anthropic));
        assert_eq!(said("curl -x http://127.0.0.1:7890 https://relay.example/v1/responses -H 'Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5'"), (None, Some(Responses), some("https://relay.example/v1"), some(KEY), None));
        // The key in a variable: set before it, or nowhere.
        assert_eq!(said("export K=sk-demo0Abc1Def2Ghi3Jkl4Mno5\ncurl https://relay.example/v1/chat/completions -H \"Authorization: Bearer $K\"").3, some(KEY));
        assert_eq!(said("curl https://relay.example/v1/chat/completions -H \"Authorization: Bearer $K\"").3, None);
        assert_eq!(said("密钥 sk-demo0Abc1Def2Ghi3Jkl4Mno5\ncurl https://relay.example/v1/chat/completions -H \"Authorization: Bearer YOUR_API_KEY\"").3, some(KEY));
        // Services known here: their own address of the interface.
        assert_eq!(said("curl https://api.deepseek.com/v1/chat/completions -H 'Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5'"), (Some("deepseek"), Some(OpenAI), some("https://api.deepseek.com"), some(KEY), None));
        assert_eq!(said("curl https://api.anthropic.com/v1/messages -H 'x-api-key: sk-ant-demo0Abc1Def2'"), (Some("claude"), Some(Anthropic), some("https://api.anthropic.com"), some("sk-ant-demo0Abc1Def2"), None));
        assert_eq!(said("curl 'https://generativelanguage.googleapis.com/v1beta/models/gemini-4-hydrogen:generateContent?key=AIzademo0Abc1Def2Ghi3'"), (Some("gemini"), None, some("https://generativelanguage.googleapis.com/v1beta/openai"), some("AIzademo0Abc1Def2Ghi3"), some("gemini-4-hydrogen")));
    }

    #[test]
    fn a_piece_of_json() {
        let whole = (None, None, some("https://relay.example/v1"), some(KEY), some("big-model"));
        assert_eq!(said(r#"{"base_url": "https://relay.example/v1", "api_key": "sk-demo0Abc1Def2Ghi3Jkl4Mno5", "model": "big-model"}"#), whole);
        assert_eq!(said(r#"{"provider": {"options": {"baseURL": "https://relay.example/v1", "apiKey": "sk-demo0Abc1Def2Ghi3Jkl4Mno5"}}, "model": "big-model"}"#), whole);
        // Not quite JSON: a comma too many, no braces, names without quotes.
        assert_eq!(said("{\n  \"baseURL\": \"https://relay.example/v1\",\n  \"apiKey\": \"sk-demo0Abc1Def2Ghi3Jkl4Mno5\",\n  \"model\": \"big-model\",\n}"), whole);
        assert_eq!(said("\"api_key\": \"sk-demo0Abc1Def2Ghi3Jkl4Mno5\", \"base_url\": \"https://relay.example/v1\", \"model\": \"big-model\""), whole);
        assert_eq!(said("base_url = \"https://relay.example/v1\"\napi_key = \"sk-demo0Abc1Def2Ghi3Jkl4Mno5\"\nmodel = \"big-model\""), whole);
        assert_eq!(said(r#"{"env": {"ANTHROPIC_AUTH_TOKEN": "sk-demo0Abc1Def2Ghi3Jkl4Mno5", "ANTHROPIC_BASE_URL": "https://relay.example"}}"#), (None, Some(Anthropic), some("https://relay.example"), some(KEY), None));
        assert_eq!(said(r#"{"base_url": "https://relay.example/v1", "wire_api": "responses", "api_key": "sk-demo0Abc1Def2Ghi3Jkl4Mno5"}"#).1, Some(Responses));
        // A stand-in is no key.
        assert_eq!(said(r#"{"base_url": "https://relay.example/v1", "api_key": "YOUR_API_KEY"}"#).3, None);
    }

    #[test]
    fn a_key_alone() {
        let of = |key: &str| said(key).0;
        assert_eq!((of("sk-ant-demo0Abc1Def2"), of("sk-proj-demo0Abc1Def2"), of("AIzademo0Abc1Def2Ghi3"), of("0123456789abcdef0123456789abcdef.AbCdEfGh01234567")), (Some("claude"), Some("openai"), Some("gemini"), Some("glm")));
        assert_eq!(said(KEY), (None, None, None, some(KEY), None));
        assert_eq!(said("我的密钥是：sk-demo0Abc1Def2Ghi3Jkl4Mno5！").3, some(KEY));
    }

    #[test]
    fn words_that_are_no_configuration() {
        for text in ["", "   ", "你好，世界", "DeepSeek", "gpt-6.2-sol", "claude-haiku-5-5-20261001", "API Key：见邮件", "sk-xxxxxxxxxxxxxxxx", "YOUR_API_KEY", "someone@relay.example", r#"{"model": "x", "messages": []}"#, "curl --help", "npm install relay-sdk@1.2.3", "ftp://relay.example/v1", "https://", "OPENAI_API_KEY=", "密钥：sk-************abcd"] { assert_eq!(read(text), None, "{text}") }
        assert_eq!(read(&"sk-demo0Abc1Def2Ghi3Jkl4Mno5 ".repeat(2000)), None);
    }

    #[test]
    fn a_service_is_known_by_its_host() {
        let address = |text: &str| { let (service, protocol, address, ..) = said(text); (service, protocol, address.unwrap()) };
        assert_eq!(address("https://api.moonshot.cn"), (Some("kimi"), None, "https://api.moonshot.cn/v1".into()));
        assert_eq!(address("https://open.bigmodel.cn/usercenter/apikeys"), (Some("glm"), None, "https://open.bigmodel.cn/api/paas/v4".into()));
        assert_eq!(address("https://platform.deepseek.com/api_keys"), (Some("deepseek"), None, "https://api.deepseek.com".into()));
        assert_eq!(address("https://api.openai.com/v1/chat/completions"), (Some("openai"), Some(OpenAI), "https://api.openai.com/v1".into()));
        // A plan's address is not left for the one paid by use, nor one country's for another's.
        assert_eq!(address("https://open.bigmodel.cn/api/coding/paas/v4"), (Some("glm"), None, "https://open.bigmodel.cn/api/coding/paas/v4".into()));
        assert_eq!(address("https://api.moonshot.ai/v1"), (Some("kimi"), None, "https://api.moonshot.ai/v1".into()));
        // A host that only ends like one is a stranger's.
        assert_eq!(address("https://not-deepseek.com/v1").0, None);
        assert_eq!(address("https://moonshot.relay.example/v1").0, None);
        // Every address a service has here is read back as that service and that interface.
        for service in &provider::PRESETS {
            for protocol in [Anthropic, OpenAI, Responses] {
                let Some(base) = service.base(protocol) else { continue };
                let found = read(base).unwrap();
                assert_eq!((found.service.map(|s| s.key), found.address.as_deref()), (Some(service.key), Some(base)), "{base}");
                assert_eq!(service.base(found.protocol.unwrap_or(service.protocol)), Some(base));
            }
        }
    }

    #[test]
    fn a_paste_is_the_fields_own_words_or_a_configuration() {
        let deepseek = Provider::from_preset(preset("deepseek").unwrap());
        let relay = Provider { base_url: "https://relay.example/v1".into(), ..Default::default() };
        let takes = |field: Field, text: &str, shown: &Provider| pasted_into(field, text, Some(shown)).is_some();
        // Each in its own place, as ever.
        assert!(!takes(Field::Key, KEY, &deepseek) && !takes(Field::Key, &format!(" {KEY}\n"), &deepseek));
        assert!(!takes(Field::Address, "https://relay.example/v1", &deepseek) && !takes(Field::Address, "https://relay.example", &deepseek));
        assert!(!takes(Field::Other, "http://127.0.0.1:7890", &deepseek) && !takes(Field::Other, "gpt-6.2-sol", &deepseek) && !takes(Field::Other, "我的中转", &deepseek) && !takes(Field::Other, KEY, &deepseek));
        // More than the field holds, or in the wrong one.
        for field in [Field::Address, Field::Key, Field::Other] {
            assert!(takes(field, "https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5", &deepseek));
            assert!(takes(field, "OPENAI_API_KEY=sk-demo0Abc1Def2Ghi3Jkl4Mno5", &deepseek));
            assert!(takes(field, "curl https://relay.example/v1/models", &deepseek));
        }
        assert!(takes(Field::Address, KEY, &deepseek) && takes(Field::Key, "https://relay.example/v1", &deepseek));
        assert!(takes(Field::Address, "https://relay.example/v1/chat/completions", &deepseek));
        assert!(takes(Field::Key, "密钥：sk-demo0Abc1Def2Ghi3Jkl4Mno5", &deepseek));
        // Claude's key does not go to DeepSeek; to a relay it may.
        assert!(takes(Field::Key, "sk-ant-demo0Abc1Def2", &deepseek) && !takes(Field::Key, "sk-ant-demo0Abc1Def2", &relay));
    }

    #[test]
    fn what_the_form_would_hold() {
        let mut settings = crate::settings::Settings::default();
        let relay = settings.add_provider(Provider { name: "我的中转".into(), base_url: "https://relay.example/v1".into(), api_key: "sk-old".into(), ..Default::default() });
        let providers = settings.providers.clone();
        let deepseek = &providers[0];
        let put = |text: &str, here: bool| read(text).unwrap().propose(&providers, Some(deepseek), here);
        // A service known here goes to the one already there, its models kept.
        let own = put("https://api.deepseek.com sk-demo0Abc1Def2Ghi3Jkl4Mno5", false);
        assert_eq!((own.at.as_ref(), own.provider.api_key.as_str()), (Some(&deepseek.id), KEY));
        assert_eq!((own.provider.protocol, &own.provider.base_url, &own.provider.models), (deepseek.protocol, &deepseek.base_url, &deepseek.models));
        // One not there yet is one more, as from its preset.
        let claude = put("sk-ant-demo0Abc1Def2", false);
        assert_eq!((claude.at.as_ref(), claude.provider.preset.as_str(), claude.provider.protocol, claude.provider.models.len()), (None, "claude", Anthropic, 3));
        // The relay's new key takes the place of its old one.
        let again = put("https://relay.example sk-demo0Abc1Def2Ghi3Jkl4Mno5", true);
        assert_eq!((again.at.as_ref(), again.provider.name.as_str(), again.provider.base_url.as_str(), again.provider.api_key.as_str()), (Some(&providers[relay].id), "我的中转", "https://relay.example/v1", KEY));
        // Another relay pasted into a form is one more, and leaves the form's own service alone.
        let other = put("curl https://other.example/v1/chat/completions -H 'Authorization: Bearer sk-demo0Abc1Def2Ghi3Jkl4Mno5' -d '{\"model\":\"big-model\"}'", true);
        assert_eq!((other.at, other.provider.title().as_str(), other.provider.protocol, other.model.as_deref()), (None, "other.example", OpenAI, Some("big-model")));
        // A key that names no service: the form it was pasted into, else a service with its address to be filled in.
        assert_eq!(put(KEY, true).at.as_ref(), Some(&deepseek.id));
        let blank = put(KEY, false);
        assert_eq!((blank.at, blank.provider.base_url.as_str(), blank.provider.api_key.as_str()), (None, "https://", KEY));
        // A plan of a service whose key is set is another account; with no key yet it is that one.
        let plan = "https://open.bigmodel.cn/api/coding/paas/v4 sk-demo0Abc1Def2Ghi3Jkl4Mno5";
        let glm = providers.iter().position(|provider| provider.preset == "glm").unwrap();
        assert_eq!(put(plan, false).at.as_ref(), Some(&providers[glm].id));
        let mut keyed = providers.clone();
        keyed[glm].api_key = "sk-set".into();
        assert_eq!(read(plan).unwrap().propose(&keyed, None, false).at, None);
        // The blank service just added by hand is the one filled in.
        let hand = Provider { id: "p9".into(), name: "服务 5".into(), base_url: "https://".into(), ..Default::default() };
        assert_eq!(read("https://new.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5").unwrap().propose(&providers, Some(&hand), true).at.as_deref(), Some("p9"));
    }

    #[test]
    fn a_key_is_never_printed() {
        assert!(!format!("{:?}", read("https://relay.example/v1 sk-demo0Abc1Def2Ghi3Jkl4Mno5")).contains("demo0"));
    }
}
