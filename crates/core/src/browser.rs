//! The browser plugin (`plugins/browser/` of the repository): tools with which the assistant works a real browser
//! window of the person's, to fetch a paper through what their institution subscribes to and to ask for one where
//! papers are asked for. It is a plugin like any other (`plugin`, `docs/PLUGINS.md`) and it is not in the app: its
//! files are fetched from the repository into the person's plugins folder, by an agent that can run commands on
//! their computer (WispTerm, Claude Code), which the person hands a prompt. What is here is what 设置 › 自定义 › 插件
//! needs for that: where the files are, the folder they go to, and the prompt. The steps the agent follows are the
//! plugin's own `SETUP.md`, fetched with it, so they change without a release of the app.

use std::path::Path;

/// The folder of the plugin among the person's plugins: what it is switched on by.
pub const FOLDER: &str = "browser";

/// Where its files are read from, and the same files where that address is not reached.
pub const SOURCE: &str = "https://raw.githubusercontent.com/xuzhougeng/WispStudy/main/plugins/browser";
pub const MIRROR: &str = "https://cdn.jsdelivr.net/gh/xuzhougeng/WispStudy@main/plugins/browser";

/// The page that says what it is.
pub const HOMEPAGE: &str = "https://github.com/xuzhougeng/WispStudy/tree/main/plugins/browser";

/// The files that make it. `SETUP.md` is what the agent setting it up reads and follows.
pub const FILES: [&str; 4] = ["plugin.json", "browser.py", "README.md", "SETUP.md"];

/// The system as a person calls it, from `std::env::consts::OS`.
fn system_name(os: &str) -> &str {
    match os {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    }
}

/// What the person hands an agent that runs commands on this computer, to have the plugin fetched into `plugins`
/// (the plugins folder, `plugin::folder`) and set up on the system `os`. It says where the steps are and what only
/// this computer knows; the steps themselves are `SETUP.md`.
pub fn prompt(plugins: &Path, os: &str, english: bool) -> String {
    let (folder, system) = (plugins.display(), system_name(os));
    if english {
        format!(
            "Please set up the browser plugin (\"{FOLDER}\") of Wisp Study on this computer. It lets the assistant in Wisp Study work a browser window of its own, to fetch the full text of papers through my institution's subscriptions and to ask for papers on request sites.\n\n\
1. Read the setup guide first and follow it step by step (it is written in Chinese; talk to me in English):\n   {SOURCE}/SETUP.md\n   If that address cannot be reached: {MIRROR}/SETUP.md\n\
2. My system is {system}. The plugins folder of Wisp Study is:\n   {folder}\n   The plugin goes into the folder \"{FOLDER}\" inside it.\n\
3. Ask me wherever a decision or an answer is mine: installing software, how I reach my institution's resources, which request sites I use. Never ask for my passwords; I sign in myself in the browser window.\n\
4. Change nothing outside that folder, and nothing in its \"work\" folder beyond the configuration file.\n\
5. When you are done, tell me what you did and what to click back in Wisp Study."
        )
    } else {
        format!(
            "请帮我在这台电脑上配置 Wisp Study 的浏览器插件（{FOLDER}）。它让 Wisp Study 里的助手操作一个专门的浏览器窗口，用来经我所在机构的订阅取文献的全文、在文献求助站点上办事。\n\n\
1. 先读配置说明，照它一步一步做：\n   {SOURCE}/SETUP.md\n   这个地址打不开时用：{MIRROR}/SETUP.md\n\
2. 我的系统是 {system}。Wisp Study 的插件文件夹是：\n   {folder}\n   插件放在其中的 {FOLDER} 文件夹里。\n\
3. 该由我决定或回答的地方就问我：装软件、我怎么访问学校的资源、用哪个求助站点。不要向我要密码，登录由我自己在浏览器窗口里做。\n\
4. 不要改这个文件夹之外的东西；它的 work 文件夹里只动配置文件。\n\
5. 做完后告诉我你做了什么，以及回到 Wisp Study 要点哪里。"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin;

    /// The plugin as the repository has it: what the prompt has fetched.
    const MANIFEST: &str = include_str!("../../../plugins/browser/plugin.json");
    const PROGRAM: &str = include_str!("../../../plugins/browser/browser.py");
    const SETUP: &str = include_str!("../../../plugins/browser/SETUP.md");

    #[test]
    fn the_prompt_says_where_the_steps_are_and_where_the_plugin_goes() {
        let folder = Path::new("/Users/ann/Library/Application Support/WispStudy/plugins");
        for english in [false, true] {
            let prompt = prompt(folder, "macos", english);
            assert!(prompt.contains("https://raw.githubusercontent.com/xuzhougeng/WispStudy/main/plugins/browser/SETUP.md"), "{prompt}");
            assert!(prompt.contains("https://cdn.jsdelivr.net/gh/xuzhougeng/WispStudy@main/plugins/browser/SETUP.md"));
            assert!(prompt.contains("/Users/ann/Library/Application Support/WispStudy/plugins") && prompt.contains("macOS"));
            // No brace of a format left unfilled.
            assert!(!prompt.contains('{') && !prompt.contains('}'), "{prompt}");
        }
        assert!(prompt(folder, "windows", false).contains("Windows") && prompt(folder, "freebsd", true).contains("freebsd"));
        assert!(prompt(folder, "macos", false).contains("不要向我要密码") && prompt(folder, "macos", true).contains("Never ask for my passwords"));
    }

    #[test]
    fn the_manifest_in_the_repository_is_one_the_app_takes_whole() {
        for os in ["macos", "windows", "linux"] {
            let (name, description, tools, problems) = plugin::parse(MANIFEST, os).unwrap();
            assert_eq!((name.as_str(), problems), (FOLDER, vec![]), "{os}");
            assert!(!description.is_empty());
            // Every tool is one the program knows, and the program has no tool the manifest leaves out.
            let known: Vec<&str> = PROGRAM.lines().filter_map(|line| line.trim().strip_prefix("\"browser_")?.split_once("\": tool_")).map(|(name, _)| name).collect();
            let mut known = known;
            let mut declared: Vec<&str> = tools.iter().map(|tool| tool.name.strip_prefix("browser_").unwrap()).collect();
            known.sort();
            declared.sort();
            assert_eq!(declared, known);
            assert_eq!(tools.len(), 8);
            for tool in &tools {
                assert_eq!(tool.command, "{python} browser.py", "{}", tool.name);
                assert!(tool.description.chars().count() > 30 && tool.input_schema["type"] == "object", "{}", tool.name);
            }
            // What leaves something on a site is asked about; going to a page and reading it is not.
            let asked: Vec<&str> = tools.iter().filter(|tool| tool.confirm).map(|tool| tool.name.as_str()).collect();
            assert_eq!(asked, ["browser_click", "browser_type", "browser_js"]);
            // Its page can try the one that needs no page open.
            assert!(tools.iter().find(|tool| tool.name == "browser_tabs").unwrap().example.is_some());
        }
    }

    #[test]
    fn the_steps_fetch_the_files_the_prompt_names() {
        for file in FILES { assert!(SETUP.contains(file), "{file}") }
        assert!(SETUP.contains(SOURCE) && SETUP.contains(MIRROR));
        // The folders the steps name are those `settings::default_root` and `plugin::folder` give.
        for place in ["~/Library/Application Support/WispStudy/plugins", "%APPDATA%\\WispStudy\\plugins", "~/.config/WispStudy/plugins"] { assert!(SETUP.contains(place), "{place}") }
    }
}
