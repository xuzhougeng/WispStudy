# 配置 Wisp Study 的浏览器插件

这一页写给替用户做配置的助手（WispTerm、Claude Code 这类能在用户电脑上运行命令的工具）。用户也可以自己照着做。

你要做成的事：把 `browser` 插件放进用户的 Wisp Study 插件文件夹，确认它在这台电脑上跑得起来，把用户怎么访问学校资源写进它的配置，最后告诉用户到 Wisp Study 里把它打开。它是什么、怎么工作，见同一个文件夹里的 `README.md`。

做的时候守这几条：

- 用用户说话的语言和他们交流。每一步做了什么、结果怎样，说给他们听。
- 只动这个插件的文件夹。更新时只替换下面列出的四个文件，`work/` 里的东西（用户的配置、浏览器的登录状态、下载的文献）一概不动、不删。
- 装软件（Python、浏览器）之前先问用户。
- 不要向用户要任何密码，也不要替他们登录：登录由用户自己在浏览器窗口里做。
- 不要改 Wisp Study 的 `settings.json`：它开着的时候会把你的改动盖掉。要在 Wisp Study 里设的东西，告诉用户在哪里点。

## 1. 找到插件文件夹

用户给你的提示词里写了插件文件夹的位置，用它。没有写时，它在 Wisp Study 的 `settings.json` 旁边的 `plugins`：

| 系统 | 位置 |
|---|---|
| macOS | `~/Library/Application Support/WispStudy/plugins` |
| Windows | `%APPDATA%\WispStudy\plugins` |
| Linux | `~/.config/WispStudy/plugins` |
| 设了环境变量 `WISP_STUDY_HOME` | `$WISP_STUDY_HOME/plugins` |

（很早的版本用的是 `WispPaper` 这个名字；那个文件夹在而 `WispStudy` 不在时，用那个。）这个文件夹不存在说明 Wisp Study 还没有装或没有运行过：先请用户装好并打开一次。

插件放在其中的 `browser` 文件夹里，下面写作 `<插件>`。

## 2. 取来插件的文件

四个文件：`plugin.json`、`browser.py`、`README.md`、`SETUP.md`。它们在 Wisp Study 的仓库里：

```
https://raw.githubusercontent.com/xuzhougeng/WispStudy/main/plugins/browser/<文件名>
```

macOS、Linux：

```sh
mkdir -p "<插件>" && cd "<插件>" && for f in plugin.json browser.py README.md SETUP.md; do curl -fsSL -o "$f" "https://raw.githubusercontent.com/xuzhougeng/WispStudy/main/plugins/browser/$f" || break; done
```

Windows（PowerShell）：

```powershell
$dir = "<插件>"; New-Item -ItemType Directory -Force $dir | Out-Null
foreach ($f in "plugin.json", "browser.py", "README.md", "SETUP.md") { Invoke-WebRequest -UseBasicParsing "https://raw.githubusercontent.com/xuzhougeng/WispStudy/main/plugins/browser/$f" -OutFile (Join-Path $dir $f) }
```

`raw.githubusercontent.com` 连不上时（在中国大陆常见），换一个来源，文件是一样的：

- `https://cdn.jsdelivr.net/gh/xuzhougeng/WispStudy@main/plugins/browser/<文件名>`
- 或者 `git clone --depth 1 --filter=blob:none --sparse https://github.com/xuzhougeng/WispStudy`，进去 `git sparse-checkout set plugins/browser`，把 `plugins/browser` 里的四个文件复制过去。
- 用户有代理时，问他们代理的地址，给下载命令用。

取完检查一下：四个文件都在、都不是空的，`plugin.json` 是合法的 JSON，`browser.py` 的开头是 `#!/usr/bin/env python3`（下到的若是一个报错的网页，说明来源不对）。

## 3. Python

插件只用 Python 3.8 以上的标准库，不用装任何包。Wisp Study 运行它用的是「设置 › 自定义 › 插件 › Python 与 R」里填的 Python；没填时是终端里的 `python3`（Windows 上是 `python`）。

```sh
python3 --version      # Windows：python --version
```

- 有，而且是 3.8 以上：往下走。
- Windows 上 `python` 打开了应用商店，或说找不到：没有装。问过用户后装一个（`winget install Python.Python.3.12`，或 python.org 的安装包，勾上「Add python.exe to PATH」），装完开一个新的终端再试。
- macOS 上没有 `python3`：`xcode-select --install`，或 `brew install python`。
- 用户想用某一个特定的 Python（conda 环境之类）：告诉他们把它的完整路径填到 Wisp Study 的「设置 › 自定义 › 插件 › Python 与 R」里。下面的命令你也用那个 Python 来运行。

## 4. 浏览器

需要一个 Chromium 系的浏览器：Chrome、Edge、Chromium、Brave 都行（Windows 自带 Edge）。Firefox 和 Safari 不行。

```sh
cd "<插件>" && python3 browser.py where
```

结果是一行 JSON，`browsers` 里是这台电脑上找到的浏览器。

- 一个都没有：问过用户后装 Chrome 或 Edge。
- 找到了，用户也没有偏好：什么都不用写，插件会用找到的第一个。
- 用户想用其中某一个，或浏览器装在不寻常的地方：把路径写进配置的 `browser`（见下一步）。

插件用的是这个浏览器的**另一个配置**（`<插件>/work/.profile`）：一个独立的窗口，和用户平时的浏览器互不相干，平时的书签、登录都不在里面。把这一点告诉用户。

## 5. 写配置

配置是 `<插件>/work/config.json`（UTF-8 的 JSON，没有就新建；已经有时在它上面改，别丢掉用户原来写的）。每一项都可以不写：

```json
{
  "browser": "",
  "args": [],
  "notes": ""
}
```

- `browser`：浏览器程序的完整路径；macOS 上可以写 `.app`。留空让插件自己找。
- `args`：启动浏览器时多给的参数（都以 `--` 开头）。用户的内网要经一个代理才到得了时，在这里写，比如 `"--proxy-server=socks5://127.0.0.1:1080"`。
- `notes`：写给 Wisp Study 助手的话，它每次打开网页都会读到。这是配置里最要紧的一项。

`notes` 写什么，问用户这几件事，照他们的回答用平实的话写下来（两千字以内）：

1. 在哪个学校或机构？
2. 平时怎么看订阅的文献：人在校园网 / 单位内网里直接看；校外用 WebVPN（地址是什么，登录后怎么去期刊的页面）；图书馆的代理（EZproxy 之类，地址是什么）；在出版商的网站上选「通过机构登录」（CARSI / Shibboleth，机构叫什么名字）；还是系统级的 VPN（那就什么都不用写）。
3. 文献求助用哪里：哪个求助站点，或图书馆的文献传递（地址是什么）。有没有规矩，比如发帖要花积分、一天能求助几篇。
4. 还有什么要助手知道的：常用的数据库、偏好的 PDF 版本等。

例子：

```
我在某某大学。在学校里时直接打开期刊的页面就有全文。不在学校时走 WebVPN：先打开 https://webvpn.example.edu.cn ，登录页出现就请我来登录；登录后在它首页的地址框里输入期刊页面的网址再打开。
学校没订的文献到科研通（https://www.ablesci.com）求助：先搜这篇有没有人求助过，没有再帮我填求助，发帖要花积分，提交前问我。
```

用户说不清楚的地方留着不写，不要替他们猜地址。

## 6. 试运行

```sh
cd "<插件>" && python3 browser.py check https://www.crossref.org/
```

这会打开那个浏览器窗口，打开给的网址，打印一行 JSON。`"ok": true`，而且 `opened` 里有标题，就是好了。网址可以换成用户学校图书馆的首页。常见的问题：

| `error` 说的 | 怎么办 |
|---|---|
| 没有找到浏览器 | 回到第 4 步 |
| 浏览器启动了，但没有打开调试端口 | 这个配置的浏览器窗口已经开着（比如上一次的没关干净）：`python3 browser.py quit`，或让用户关掉那个窗口，再试。若所在单位用策略禁了浏览器的远程调试，换另一个浏览器（在 `browser` 里写 Edge 或 Chrome 的路径）。 |
| 这个网址打不开 | 是网络的事：换一个用户确实打得开的网址再试；要代理时写进 `args`，然后 `python3 browser.py quit` 让它下次带着新参数启动 |

## 7. 请用户登录

窗口开着的时候，请用户在**这个窗口**里把用得着的网站各登录一次：学校的图书馆或 WebVPN、求助站点。登录状态留在这个浏览器配置里，以后不用再登；学校的登录过期了再登一次就行。密码由用户自己输入，浏览器问要不要保存密码时由用户决定。

用户登录完后，可以再看一眼：

```sh
python3 browser.py call browser_tabs '{}'
```

## 8. 在 Wisp Study 里打开它

告诉用户：

1. 回到 Wisp Study，打开「设置 › 自定义 › 插件」。列表里现在有「browser」（如果还是「未安装」，切到别的窗口再切回来，它会重新读一遍）。
2. 打开它的开关，在弹出的提示里点「启用」。
3. 点进去，在 `browser_tabs` 那一行点「试运行」，应当列出刚才的标签页。
4. 之后在对话里直接说，比如「这篇文献学校应该订了，用浏览器把全文取回来」「到求助站点看看这篇有没有人应助」。打开网页、读页面不会问；点按钮、填字之前会弹出卡片问一次。

最后把你做了的事列给用户：文件放在了哪里，用的是哪个浏览器、哪个 Python，`notes` 里写了什么。

## 以后更新

重新做第 2 步，四个文件换成新的就行。`work/` 不动。
