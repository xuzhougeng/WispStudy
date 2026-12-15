#!/usr/bin/env python3
"""browser：让 Wisp Study 的助手操作一个真实、看得见的浏览器窗口。

它是一个 Wisp Study 插件（docs/PLUGINS.md）：每次调用启动一次这个文件，参数是标准输入里的一个 JSON 对象，
被调用的工具名在环境变量 WISP_TOOL 里，打印到标准输出的文字就是交给助手的结果。

做法参考了 GenericAgent（https://github.com/lsdefine/GenericAgent）的浏览器控制：用真实的、保留登录状态的
浏览器，而不是无头浏览器；把页面精简成助手读得动的文字；点击用浏览器自己的输入事件。不同的是，这里不往
用户日常用的浏览器里装扩展，而是用 Chrome / Edge 自带的调试端口（DevTools Protocol）连一个**单独的浏览器
配置**（工作文件夹里的 .profile）：助手只碰得到用户在这个窗口里登录过的网站。

只用 Python 3.8+ 的标准库。也可以在终端里直接运行，配置时用：

    python3 browser.py check [网址]     找到浏览器、打开窗口、（给了网址时）打开它，结果是一行 JSON
    python3 browser.py call 工具名 '{"参数": "值"}'    像 Wisp Study 那样调用一个工具
    python3 browser.py where            只打印各个路径，不启动浏览器
    python3 browser.py quit             关掉这个浏览器窗口
"""

import base64
import html
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import unicodedata
import urllib.parse
import urllib.request
import zlib

WINDOWS = os.name == "nt"
MAC = sys.platform == "darwin"

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ.get("WISP_WORK_DIR") or os.path.join(HERE, "work")
CONFIG = os.path.join(WORK, "config.json")
STATE = os.path.join(WORK, ".state.json")
LOCK = os.path.join(WORK, ".lock")
DOWNLOADS = os.path.join(WORK, "downloads")
SHOTS = os.path.join(WORK, "shots")

# 一次交给助手的页面文字：打开、点击之后少一些，专门读的时候多一些。Wisp Study 只留标准输出的前两万字符。
PAGE_CHARS = 10000
READ_CHARS = 15000
# 一次下载最多等多久（秒）。工具的 timeout 是 300。
DOWNLOAD_WAIT = 240
# 除了正在读的这一页，另有这么多标签页开着时，提醒助手把用完的关掉。
PILE = 3
# 这些文件不留在下载文件夹里：文献和附件用不到能直接运行的东西。
REFUSED = {"exe", "msi", "dmg", "pkg", "app", "bat", "cmd", "com", "scr", "ps1", "vbs", "js", "jar", "sh", "apk", "deb", "rpm", "lnk", "command", "hta", "pif"}


class Failure(Exception):
    """这次调用没有做成，原因是一句给助手看的话。"""


def fail(message):
    print(message, file=sys.stderr)
    sys.exit(2)


# ---------------------------------------------------------------------------------------------------------------
# 配置和状态


def load(path):
    try:
        with open(path, encoding="utf-8-sig") as file:
            data = json.load(file)
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def save(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".tmp", "w", encoding="utf-8") as file:
        json.dump(data, file, ensure_ascii=False, indent=2)
    os.replace(path + ".tmp", path)


def profile_dir(config):
    """浏览器配置放在哪里：默认是工作文件夹里的 .profile（以点开头，Wisp Study 找图片时不会翻它）。"""
    chosen = str(config.get("profile") or "").strip()
    return os.path.abspath(os.path.expanduser(chosen)) if chosen else os.path.join(WORK, ".profile")


def candidates():
    """这台电脑上可能有的 Chromium 系浏览器，按先后试。"""
    if MAC:
        names = [("Google Chrome", "Google Chrome"), ("Microsoft Edge", "Microsoft Edge"), ("Chromium", "Chromium"), ("Brave Browser", "Brave Browser"), ("Google Chrome for Testing", "Google Chrome for Testing")]
        roots = ["/Applications", os.path.expanduser("~/Applications")]
        return [os.path.join(root, app + ".app", "Contents", "MacOS", binary) for app, binary in names for root in roots]
    if WINDOWS:
        roots = [os.environ.get(name, "") for name in ("PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA")]
        tails = [r"Google\Chrome\Application\chrome.exe", r"Microsoft\Edge\Application\msedge.exe", r"Chromium\Application\chrome.exe", r"BraveSoftware\Brave-Browser\Application\brave.exe"]
        return [os.path.join(root, tail) for tail in tails for root in roots if root]
    found = [shutil.which(name) for name in ("google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "microsoft-edge-stable", "brave-browser")]
    return [path for path in found if path]


def browser_path(config):
    chosen = str(config.get("browser") or "").strip()
    if chosen:
        chosen = os.path.expanduser(chosen)
        # macOS 上写的是 .app 时，里面的程序才是要启动的。
        if MAC and chosen.rstrip("/").endswith(".app"):
            inside = os.path.join(chosen, "Contents", "MacOS")
            programs = sorted(os.listdir(inside)) if os.path.isdir(inside) else []
            name = os.path.basename(chosen.rstrip("/"))[:-4]
            chosen = os.path.join(inside, name if name in programs else (programs[0] if programs else name))
        if not os.path.isfile(chosen):
            raise Failure("配置里写的浏览器不在了：%s。改 %s 里的 browser，或删掉这一项让插件自己找。" % (chosen, CONFIG))
        return chosen
    for path in candidates():
        if os.path.isfile(path):
            return path
    raise Failure("没有找到 Chrome、Edge 或别的 Chromium 系浏览器。装一个，或在 %s 的 browser 里写上它的路径（配置方法见插件文件夹里的 SETUP.md）。" % CONFIG)


# ---------------------------------------------------------------------------------------------------------------
# 一次只做一件事：两个调用同时动一个标签页会乱。锁跟着进程走，进程没了锁就没了。


class Lock:
    def __init__(self, wait=90):
        os.makedirs(WORK, exist_ok=True)
        self.file = open(LOCK, "a+")
        deadline = time.time() + wait
        while True:
            try:
                if WINDOWS:
                    import msvcrt
                    self.file.seek(0)
                    msvcrt.locking(self.file.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(self.file.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                return
            except OSError:
                if time.time() >= deadline:
                    raise Failure("浏览器正被另一次调用占着，等它结束再试。")
                time.sleep(0.2)


# ---------------------------------------------------------------------------------------------------------------
# 找到正在运行的浏览器，或者启动它


def http_json(port, path, timeout=3):
    # 不经过系统代理：这是在和本机的浏览器说话。
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open("http://127.0.0.1:%d%s" % (port, path), timeout=timeout) as answer:
        return json.loads(answer.read().decode("utf-8"))


def running(profile):
    """这个配置的浏览器正在运行时，它的调试端口和版本；没有运行时是 None。

    端口不是固定的：浏览器启动时自己挑一个，写在配置文件夹的 DevToolsActivePort 里。所以连上的一定是这个
    配置的浏览器，不会是别的程序。
    """
    try:
        with open(os.path.join(profile, "DevToolsActivePort"), encoding="utf-8") as file:
            port = int(file.readline().strip())
        version = http_json(port, "/json/version")
        return port, version
    except (OSError, ValueError):
        return None


def first_preferences(profile):
    """这个配置第一次启动前写下的设置：PDF 不在浏览器里打开而是下载，下载不弹窗、落在工作文件夹里。"""
    file = os.path.join(profile, "Default", "Preferences")
    if os.path.exists(file):
        return
    save(file, {
        "plugins": {"always_open_pdf_externally": True},
        "download": {"default_directory": DOWNLOADS, "prompt_for_download": False, "directory_upgrade": True},
        "profile": {"name": "Wisp Study"},
    })


def extra_args(config):
    """配置里给浏览器多加的参数。"""
    extra = [str(arg) for arg in config.get("args") or [] if str(arg).startswith("--")]
    # 这几项是插件自己要定的，配置里再写也不算。
    return [arg for arg in extra if not arg.startswith(("--remote-debugging", "--user-data-dir", "--headless"))]


def proxy_said(args):
    """proxy_args 的结果，说给人听。"""
    if not args:
        return "照系统的代理设置"
    if args[0] == "--no-proxy-server":
        return "不走代理"
    return "走代理 " + args[0].split("=", 1)[-1]


def proxy_args(extra, wanted):
    """浏览器走哪个代理。配置的 args 里写了就照它；没写时照 Wisp Study「设置 › 网络 › 查找全文」的那一项
    （WISP_FULLTEXT_PROXY）：direct 是不走代理，哪怕系统开着代理，这样出版商看到的是这台电脑自己的网络
    （校园网）；一个地址就走它；空的（在终端里运行、旧版的 Wisp Study）什么都不加，浏览器照系统的设置。
    浏览器只在启动时读这些，改了之后要 quit 再开。"""
    if any(arg.startswith(("--proxy-", "--no-proxy-server")) for arg in extra):
        return []
    wanted = (wanted or "").strip()
    if wanted.lower() == "direct":
        return ["--no-proxy-server"]
    if "://" in wanted:
        # 浏览器的这个参数不收账号密码：带了的去掉，由用户在弹出的框里自己填。
        scheme, rest = wanted.split("://", 1)
        return ["--proxy-server=%s://%s" % (scheme, rest.rsplit("@", 1)[-1].rstrip("/"))]
    return []


def start(config):
    """启动浏览器，等它的调试端口。浏览器要比这次调用活得久，所以和这个进程脱开。"""
    program = browser_path(config)
    profile = profile_dir(config)
    os.makedirs(profile, exist_ok=True)
    os.makedirs(DOWNLOADS, exist_ok=True)
    first_preferences(profile)
    try:
        os.remove(os.path.join(profile, "DevToolsActivePort"))
    except OSError:
        pass
    extra = extra_args(config)
    extra += proxy_args(extra, os.environ.get("WISP_FULLTEXT_PROXY", ""))
    # 被别的窗口挡着时页面照常加载；关掉再开时接着上次的标签页和会话（学校的登录往往只在这次会话里有效）。
    command = [program, "--remote-debugging-port=0", "--user-data-dir=" + profile, "--no-first-run", "--no-default-browser-check", "--disable-backgrounding-occluded-windows", "--restore-last-session"] + extra
    quiet = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    try:
        if WINDOWS:
            detached = 0x00000008 | 0x00000200  # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
            try:
                subprocess.Popen(command, creationflags=detached | 0x01000000, close_fds=True, **quiet)  # CREATE_BREAKAWAY_FROM_JOB
            except OSError:
                subprocess.Popen(command, creationflags=detached, close_fds=True, **quiet)
        else:
            subprocess.Popen(command, start_new_session=True, close_fds=True, **quiet)
    except OSError as err:
        raise Failure("无法启动浏览器 %s：%s" % (program, err))
    deadline = time.time() + 30
    while time.time() < deadline:
        found = running(profile)
        if found:
            return found
        time.sleep(0.25)
    raise Failure("浏览器启动了，但 30 秒内没有打开调试端口。如果这个配置的浏览器窗口已经开着（不是插件启动的），关掉它再试；配置文件夹是 %s。" % profile)


# ---------------------------------------------------------------------------------------------------------------
# WebSocket 和 DevTools Protocol，够用的那一点


class Socket:
    def __init__(self, port, path):
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        # 不带 Origin：浏览器只接受不是网页发起的连接。
        request = "GET %s HTTP/1.1\r\nHost: 127.0.0.1:%d\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n\r\n" % (path, port, key)
        self.sock.sendall(request.encode("ascii"))
        head = b""
        while b"\r\n\r\n" not in head:
            chunk = self.sock.recv(4096)
            if not chunk:
                raise Failure("浏览器的调试端口没有接受连接。")
            head += chunk
        head, _, rest = head.partition(b"\r\n\r\n")
        if b" 101 " not in head.split(b"\r\n")[0]:
            raise Failure("浏览器的调试端口拒绝了连接：%s" % head.split(b"\r\n")[0].decode("latin-1"))
        self.buffer = bytearray(rest)
        self.parts = []

    def send(self, text, opcode=1):
        data = text if isinstance(text, bytes) else text.encode("utf-8")
        size = len(data)
        head = bytearray([0x80 | opcode])
        if size < 126:
            head.append(0x80 | size)
        elif size < 65536:
            head.append(0x80 | 126)
            head += struct.pack(">H", size)
        else:
            head.append(0x80 | 127)
            head += struct.pack(">Q", size)
        mask = os.urandom(4)
        head += mask
        if size:
            pad = (mask * (size // 4 + 1))[:size]
            data = (int.from_bytes(data, "big") ^ int.from_bytes(pad, "big")).to_bytes(size, "big")
        self.sock.settimeout(30)
        self.sock.sendall(bytes(head) + data)

    def frame(self):
        """缓冲里一个完整的帧，还不完整时是 None。"""
        buffer = self.buffer
        if len(buffer) < 2:
            return None
        size, at = buffer[1] & 0x7F, 2
        if size == 126:
            if len(buffer) < 4:
                return None
            size, at = struct.unpack(">H", bytes(buffer[2:4]))[0], 4
        elif size == 127:
            if len(buffer) < 10:
                return None
            size, at = struct.unpack(">Q", bytes(buffer[2:10]))[0], 10
        masked = buffer[1] & 0x80
        if masked:
            at += 4
        if len(buffer) < at + size:
            return None
        payload = bytes(buffer[at:at + size])
        if masked:
            mask = bytes(buffer[at - 4:at])
            payload = bytes(byte ^ mask[i % 4] for i, byte in enumerate(payload))
        first = buffer[0]
        del buffer[:at + size]
        return bool(first & 0x80), first & 0x0F, payload

    def receive(self, timeout):
        """下一条消息；timeout 秒内没有时是 None。"""
        deadline = time.time() + timeout
        while True:
            frame = self.frame()
            if frame is None:
                left = deadline - time.time()
                if left <= 0:
                    return None
                self.sock.settimeout(left)
                try:
                    chunk = self.sock.recv(1 << 20)
                except socket.timeout:
                    return None
                except OSError as err:
                    raise Failure("和浏览器的连接断了：%s" % err)
                if not chunk:
                    raise Failure("浏览器关掉了。")
                self.buffer += chunk
                continue
            final, opcode, payload = frame
            if opcode == 9:
                self.send(payload, opcode=10)
            elif opcode == 8:
                raise Failure("浏览器关掉了连接。")
            elif opcode in (0, 1, 2):
                self.parts.append(payload)
                if final:
                    whole, self.parts = b"".join(self.parts), []
                    return whole.decode("utf-8", "replace")


class Cdp:
    def __init__(self, port, path):
        self.socket = Socket(port, path)
        self.sent = 0
        self.events = []
        # 页面弹出的 alert / confirm 对话框：不处理的话页面就卡住了。都按「确定」，说给助手听。
        self.dialogs = []

    def post(self, method, params=None, session=None):
        self.sent += 1
        message = {"id": self.sent, "method": method, "params": params or {}}
        if session:
            message["sessionId"] = session
        self.socket.send(json.dumps(message))
        return self.sent

    def heard(self, message):
        if "method" not in message:
            return
        if message["method"] == "Page.javascriptDialogOpening":
            said = message.get("params", {})
            self.dialogs.append("%s「%s」" % (said.get("type", "alert"), str(said.get("message", ""))[:200]))
            self.post("Page.handleJavaScriptDialog", {"accept": True}, message.get("sessionId"))
            return
        self.events.append(message)

    def call(self, method, params=None, session=None, timeout=30):
        sent = self.post(method, params, session)
        deadline = time.time() + timeout
        while True:
            text = self.socket.receive(max(0.01, deadline - time.time()))
            if text is None:
                raise Failure("浏览器 %d 秒内没有回答（%s）。" % (timeout, method))
            message = json.loads(text)
            if message.get("id") == sent:
                if "error" in message:
                    raise Failure("浏览器没有照做（%s）：%s" % (method, message["error"].get("message", "")))
                return message.get("result", {})
            self.heard(message)

    def pump(self, seconds):
        """听 seconds 秒浏览器说的事。"""
        deadline = time.time() + seconds
        while True:
            left = deadline - time.time()
            if left <= 0:
                return
            text = self.socket.receive(left)
            if text is not None:
                self.heard(json.loads(text))

    def take(self, method, session=None):
        """已经听到的这类事，取走。"""
        kept, taken = [], []
        for event in self.events:
            if event["method"] == method and (session is None or event.get("sessionId") == session):
                taken.append(event.get("params", {}))
            else:
                kept.append(event)
        self.events = kept
        return taken


# ---------------------------------------------------------------------------------------------------------------
# 在页面里运行的脚本

# 把页面读成文字：看得见的内容一行一行，能点、能填的元素前面有编号 [n]，编号留在页面的 window.__wisp 里，
# 之后的点击和填写按编号找元素。同源的内嵌页面和开放的 shadow DOM 一并读进来。
SNAPSHOT = r"""(() => {
  const refs = [], lines = [];
  let cur = '', inline = 0;
  const brk = () => { if (inline) { cur += ' '; return; } const t = cur.replace(/[\s ]+/g, ' ').trim(); if (t) lines.push(t); cur = ''; };
  const SKIP = new Set(['SCRIPT','STYLE','NOSCRIPT','TEMPLATE','HEAD','META','LINK','SVG','CANVAS','VIDEO','AUDIO','OBJECT','EMBED','MAP','PARAM','SOURCE','TRACK','DATALIST']);
  const BLOCK = new Set(['ADDRESS','ARTICLE','ASIDE','BLOCKQUOTE','DD','DETAILS','DIALOG','DIV','DL','DT','FIELDSET','FIGCAPTION','FIGURE','FOOTER','FORM','H1','H2','H3','H4','H5','H6','HEADER','LI','MAIN','NAV','OL','P','PRE','SECTION','TABLE','TR','UL','TBODY','THEAD','TFOOT','CAPTION','SUMMARY']);
  const ROLES = new Set(['button','link','tab','menuitem','menuitemcheckbox','menuitemradio','checkbox','radio','option','switch','combobox','textbox','searchbox','treeitem']);
  const clip = (s, n) => { s = String(s || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; };
  const quote = (s, n) => '"' + clip(s, n).replace(/"/g, "'") + '"';
  const control = (el, tag) => tag === 'BUTTON' || tag === 'SELECT' || tag === 'TEXTAREA' || (tag === 'A' && el.hasAttribute('href')) || (tag === 'INPUT' && el.type !== 'hidden');
  const acts = (el, tag, style) => {
    if (control(el, tag) || tag === 'SUMMARY') return true;
    const role = el.getAttribute('role');
    if (role && ROLES.has(role)) return true;
    if (el.isContentEditable) return !(el.parentElement && el.parentElement.isContentEditable);
    if (el.hasAttribute('onclick')) return true;
    if (style.cursor === 'pointer') { const p = el.parentElement; return !(p && getComputedStyle(p).cursor === 'pointer'); }
    return false;
  };
  const where = (el) => {
    const raw = el.getAttribute('href') || '';
    if (raw.startsWith('#') || raw.toLowerCase().startsWith('javascript:')) return raw.startsWith('#') ? '#' : 'javascript';
    try { const u = new URL(el.href, location.href); return clip(u.origin === location.origin ? u.pathname + u.search : u.host + u.pathname + u.search, 90); } catch (e) { return clip(raw, 90); }
  };
  const open = (el, tag) => {
    const n = refs.push(el);
    const bits = [];
    if (tag === 'A') bits.push(where(el));
    else if (tag === 'INPUT') {
      bits.push(el.type || 'text');
      if (el.name) bits.push('name=' + clip(el.name, 30));
      const label = el.labels && el.labels[0] ? el.labels[0].innerText : el.getAttribute('aria-label');
      if (label) bits.push('label=' + quote(label, 40));
      if (el.placeholder) bits.push('placeholder=' + quote(el.placeholder, 40));
      if (el.type === 'checkbox' || el.type === 'radio') { if (el.checked) bits.push('checked'); }
      else if (el.type === 'password') { if (el.value) bits.push('（已填）'); }
      else if (el.value) bits.push('value=' + quote(el.value, 60));
    } else if (tag === 'TEXTAREA') {
      if (el.name) bits.push('name=' + clip(el.name, 30));
      if (el.placeholder) bits.push('placeholder=' + quote(el.placeholder, 40));
      if (el.value) bits.push('value=' + quote(el.value, 80));
    } else if (tag === 'SELECT') {
      if (el.name) bits.push('name=' + clip(el.name, 30));
      const chosen = el.selectedOptions && el.selectedOptions[0];
      if (chosen) bits.push('选中=' + quote(chosen.text, 30));
      bits.push('选项=' + Array.from(el.options).slice(0, 15).map(o => clip(o.text, 30)).join(' / ') + (el.options.length > 15 ? ' / …共 ' + el.options.length + ' 项' : ''));
    } else {
      const role = el.getAttribute('role');
      if (role) bits.push('role=' + role);
      if (tag === 'BUTTON' && el.type === 'submit' && el.form) bits.push('submit');
    }
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') bits.push('disabled');
    const name = tag.toLowerCase();
    // 输入框、下拉框说完就完了，里面没有要读的字。
    const alone = tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
    cur += ' [' + n + ']<' + name + (bits.length ? ' ' + bits.join(' ') : '') + (alone ? '> ' : '>');
    return alone ? '' : name;
  };
  const walkAll = (nodes) => { for (const node of nodes) walk(node); };
  const walk = (node) => {
    if (node.nodeType === 3) { cur += node.nodeValue; return; }
    if (node.nodeType !== 1) return;
    const el = node, tag = el.tagName.toUpperCase();
    if (SKIP.has(tag)) return;
    const style = getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse') return;
    if (tag === 'BR') { brk(); return; }
    if (tag === 'HR') { brk(); return; }
    if (tag === 'IMG') { const alt = el.getAttribute('alt'); if (alt && alt.trim().length > 2) cur += ' 〔图：' + clip(alt, 60) + '〕 '; return; }
    if (tag === 'IFRAME' || tag === 'FRAME') {
      let doc = null;
      try { doc = el.contentDocument; } catch (e) {}
      brk();
      if (doc && doc.body) { lines.push('〔内嵌页面〕'); walk(doc.body); brk(); lines.push('〔内嵌页面结束〕'); }
      else if (el.src) lines.push('〔内嵌页面，在另一个网站上，这里读不到：' + clip(el.src, 160) + '〕');
      return;
    }
    const block = BLOCK.has(tag) || (style.display !== 'inline' && style.display !== 'inline-block' && style.display !== 'contents' && !style.display.startsWith('inline') && tag !== 'TD' && tag !== 'TH' && tag !== 'A' && tag !== 'SPAN' && tag !== 'LABEL' && tag !== 'BUTTON');
    if (block) brk();
    if (/^H[1-6]$/.test(tag) && !inline) cur += '#'.repeat(+tag[1]) + ' ';
    if (tag === 'LI' && !inline) cur += '- ';
    const acting = acts(el, tag, style);
    // 链接、按钮里面不再编号，除非里面还有真正的控件。
    const numbered = acting && (!inline || control(el, tag));
    let name = '', before = 0;
    if (numbered) name = open(el, tag);
    if (name) { before = cur.length; inline++; }
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') { /* 说过了 */ }
    else if (el.shadowRoot) walkAll(el.shadowRoot.childNodes);
    else if (tag === 'SLOT') { const given = el.assignedNodes({flatten: true}); walkAll(given.length ? given : el.childNodes); }
    else walkAll(el.childNodes);
    if (name) {
      inline--;
      if (!cur.slice(before).trim()) { const img = el.querySelector('img[alt]'); cur += clip(el.getAttribute('aria-label') || el.getAttribute('title') || (img && img.alt) || el.value || '', 80); }
      cur += '</' + name + '> ';
    }
    if (tag === 'TD' || tag === 'TH') cur += ' | ';
    if (block) brk();
  };
  if (document.body) walk(document.body);
  inline = 0; brk();
  window.__wisp = {refs: refs, at: Date.now()};
  return {title: document.title, url: location.href, text: lines.join('\n'), refs: refs.length, ready: document.readyState, type: document.contentType, hidden: document.visibilityState !== 'visible', gate: __GATE__};
})()"""

# 这一页是不是在要一个人来证明自己是人。wall：整页就是验证（过了它才有内容），这时插件不点、不填、不运行脚本；
# captcha：页面里嵌着一个验证（登录、发帖的表单里常有），只提醒那一步归用户。只在页面上到处都有的东西不算：
# Cloudflare 给普通页面也加的检测脚本、reCAPTCHA v3 看不见的那个框。
GATE = r"""(() => {
  const text = (document.body ? document.body.innerText : '').replace(/\s+/g, ' ').trim();
  const said = (document.title + ' ' + text).toLowerCase();
  const short = text.length < 600;
  const seen = (el) => { if (!el) return false; const box = el.getBoundingClientRect(), style = getComputedStyle(el); return box.width > 30 && box.height > 30 && style.visibility !== 'hidden' && style.display !== 'none'; };
  const frame = (...parts) => Array.from(document.querySelectorAll('iframe')).some(f => seen(f) && parts.every(part => part[0] === '!' ? !(f.src || '').includes(part.slice(1)) : (f.src || '').includes(part)));
  const any = (selector) => Array.from(document.querySelectorAll(selector)).some(seen);
  let wall = '', captcha = '';
  if (typeof window._cf_chl_opt !== 'undefined' || (short && /^(just a moment|请稍候|稍候片刻)/.test(document.title.trim().toLowerCase()))) wall = 'Cloudflare';
  else if (said.includes('are you a robot') && (said.includes('confirm you are a human') || said.includes('captcha challenge'))) wall = 'Are you a robot?';
  else if (any('#px-captcha') || (short && said.includes('press & hold'))) wall = 'Press & Hold';
  else if (frame('captcha-delivery.com')) wall = 'DataDome';
  else if (short && (location.pathname.startsWith('/sorry/') || said.includes('unusual traffic'))) wall = 'unusual traffic';
  else if (short) { const found = said.match(/verif(y|ying) (that )?you('| a)re (a )?human|are you a robot|i'?m not a robot|prove you('| a)re (a )?human|human verification|人机验证|安全验证|真人验证|滑动验证|滑块验证|拖动滑块|请完成验证|点击按钮进行验证|完成验证后/); if (found) wall = found[0]; }
  if (frame('/recaptcha/', '/bframe')) captcha = 'reCAPTCHA';
  else if (frame('/recaptcha/', '/anchor', '!size=invisible')) captcha = 'reCAPTCHA';
  else if (frame('hcaptcha.com')) captcha = 'hCaptcha';
  else if (frame('challenges.cloudflare.com')) captcha = 'Cloudflare Turnstile';
  else if (frame('captcha.gtimg.com') || frame('captcha.qcloud.com') || frame('turing.captcha')) captcha = '腾讯验证码';
  else if (any('.geetest_holder, .geetest_captcha, .geetest_box, .geetest_panel')) captcha = '极验';
  else if (any('.nc_wrapper, .nc-container, #nc_1_wrapper, #aliyunCaptcha-sliding-body')) captcha = '滑块验证';
  else if (any('.yidun, .yidun_panel')) captcha = '易盾验证';
  // 嵌着验证、字很少、又没有可写的地方的一页，整页就是那个验证。
  if (!wall && captcha && short && !any('textarea, input[type=text], input[type=search], input[type=email], input:not([type])')) wall = captcha;
  return {wall: wall, captcha: wall ? '' : captcha};
})()"""

SNAPSHOT = SNAPSHOT.replace("__GATE__", GATE)

# 这一页是哪篇文献的（出版商写在 meta 里的 DOI 和题目），和它给不给看全文：named 是网站认出的机构，wall 是要人买的
# 按钮或标题，open 是说可以看的话，told 是明说机构没有权限的话，chooser 是让人选学校的一页。只认写得明白的。
ACCESS = r"""((notes) => {
  const clip = (s, n) => { s = String(s || '').replace(/\s+/g, ' ').trim(); return s.length > n ? s.slice(0, n) + '…' : s; };
  const metas = Array.from(document.querySelectorAll('meta[name], meta[property]'));
  const meta = (...names) => { for (const name of names) for (const m of metas) if ((m.getAttribute('name') || m.getAttribute('property') || '').toLowerCase() === name && m.content.trim()) return m.content.trim(); return ''; };
  let doi = '';
  for (const name of ['citation_doi', 'prism.doi', 'bepress_citation_doi', 'dc.identifier']) { const found = meta(name).match(/10\.\d{4,9}\/\S+/); if (found) { doi = found[0]; break; } }
  const title = meta('citation_title', 'bepress_citation_title') || (doi ? meta('dc.title', 'og:title') : '');
  const all = document.body ? document.body.innerText : '';
  const edges = all.length > 12000 ? all.slice(0, 8000) + '\n' + all.slice(-4000) : all;
  // 「Access provided by 某某大学」：像一个机构的名字，或用户的说明里提到过的，才算。
  let named = '';
  for (const found of edges.matchAll(/(?:access (?:is )?(?:provided|brought to you)|brought to you) by[ \t]*:?\s*([^\n]{2,120})/gi)) {
    const name = clip(found[1], 80);
    if (/your (institution|organi[sz]ation|library)/i.test(name)) continue;
    if (/univers|college|institut|school|academy|librar|hospital|cent(er|re)|laborator|consorti|大学|学院|学校|研究|医院|图书馆|科学院/i.test(name) || (name.length > 2 && notes.toLowerCase().includes(name.toLowerCase()))) { named = name; break; }
  }
  const seen = (el) => { const box = el.getBoundingClientRect(), style = getComputedStyle(el); return box.width > 0 && box.height > 0 && style.visibility !== 'hidden' && style.display !== 'none'; };
  const ASKS = /^(purchase (pdf|access|instant access|(this |the )?(article|chapter))|buy (now|pdf|article|chapter|(this |the )?(article|chapter))|get (full )?access|rent (or buy|this article)|add to cart|access this article|购买(本文|全文|文章|单篇|pdf))/i;
  let wall = '';
  for (const el of document.querySelectorAll('a, button, [role=button], input[type=submit], h1, h2, h3, h4, h5')) {
    const text = clip(el.innerText || el.value, 80);
    if (text.length < 80 && ASKS.test(text) && seen(el)) { wall = text; break; }
  }
  const main = document.querySelector('main, [role=main], article');
  const open = /^\s*(you have (full |complete |free )?access.*|full text access|full access|free access|free to read|open access|开放获取)\s*$/im.test(main ? main.innerText : all);
  const no = all.match(/(?<!\b(?:if|whether|when) )\b(?:your|this) (?:institution|organi[sz]ation|library) (?:currently )?(?:does not|doesn['’]t|do not) (?:currently )?(?:have (?:access|a subscription)|subscribe)[^\n.]{0,80}|\bnot (?:included in|covered by|part of) your (?:institution|organi[sz]ation|library)['’]?s?[^\n.]{0,60}|(?<!如果|若|如)(?:您|你|贵)?(?:所在)?的?(?:机构|学校|单位)(?:没有|尚未|暂未|未)(?:订阅|购买|订购|开通)[^\n。]{0,40}/i);
  const chooser = /access through your (institution|organi[sz]ation)|(find|select|choose|search for) your (institution|organi[sz]ation)|institutional (login|log in|sign in)|选择(您|你)?(所在)?的?(机构|学校)/i.test(document.title) || /(^|[\/.])(wayf|ssostart|institution-?login|institutional-?login|find-?institution|wayfinder|shibboleth\/ds)([\/.?]|$)/i.test(location.host + location.pathname);
  return {doi: doi, title: clip(title, 400), named: named, wall: wall, open: open, told: no ? clip(no[0], 160) : '', chooser: chooser, secret: Array.from(document.querySelectorAll('input[type=password]')).some(seen)};
})(__NOTES__)"""

# 按编号找元素，说出它是什么。其余在页面里做的事都从这里开始。
FIND = r"""
const __el = (n) => {
  const kept = window.__wisp && window.__wisp.refs;
  if (!kept) return {error: '页面已经换了（或者还没读过）：先用 browser_read 读这一页，再按新的编号来。'};
  const el = kept[n - 1];
  if (!el) return {error: '这一页没有编号 ' + n + '：编号以最近一次读到的页面为准，先用 browser_read 再读一次。'};
  if (!el.isConnected) return {error: '编号 ' + n + ' 的元素已经不在页面上了：先用 browser_read 再读一次。'};
  return {el: el};
};
const __say = (el) => {
  const text = (s) => String(s || '').replace(/\s+/g, ' ').trim();
  const img = el.querySelector && el.querySelector('img[alt]');
  const field = el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT';
  const push = el.tagName === 'INPUT' && /^(button|submit|reset)$/.test(el.type);
  // 元素上写着的字。输入框没有写在自己身上的字，说它的标签、提示或名字，这些不拿来和助手说的字核对。
  const shown = field && !push ? '' : (text(el.innerText) || (push ? text(el.value) : '') || text(el.getAttribute('aria-label')) || text(el.getAttribute('title')) || text(img && img.alt));
  const named = text(el.labels && el.labels[0] && el.labels[0].innerText) || text(el.getAttribute('aria-label')) || text(el.getAttribute('placeholder')) || text(el.getAttribute('name'));
  return {tag: el.tagName.toLowerCase(), type: el.type || '', label: (shown || named).slice(0, 200), sure: !!shown, href: el.tagName === 'A' ? el.href : ''};
};
"""

# 点之前：把元素挪到看得见的地方，算出点哪里，看那里是不是真的是它。
AIM = r"""((n) => {
  const got = __el(n);
  if (got.error) return got;
  const el = got.el;
  el.scrollIntoView({block: 'center', inline: 'center', behavior: 'instant'});
  const box = el.getBoundingClientRect();
  let x = box.left + box.width / 2, y = box.top + box.height / 2;
  let hit = box.width > 0 && box.height > 0;
  if (hit && el.ownerDocument === document) { const top = document.elementFromPoint(x, y); hit = !!top && (top === el || el.contains(top) || top.contains(el)); }
  // 内嵌页面里的元素：加上各层内嵌页面在外层页面里的位置。
  let view = el.ownerDocument.defaultView;
  while (view && view !== window && view.frameElement) { const frame = view.frameElement.getBoundingClientRect(); x += frame.left; y += frame.top; view = view.parent; }
  return Object.assign(__say(el), {x: x, y: y, hit: hit, disabled: !!el.disabled, hidden: document.visibilityState !== 'visible'});
})"""

PRESS = r"""((n) => { const got = __el(n); if (got.error) return got; got.el.click(); return {ok: true}; })"""

LINK = r"""((n) => {
  const got = __el(n);
  if (got.error) return got;
  const a = got.el.closest ? got.el.closest('a[href]') : null;
  if (!a) return Object.assign(__say(got.el), {error: '编号 ' + n + ' 不是链接：按钮、菜单这些用 browser_click 点。'});
  return Object.assign(__say(a), {from: location.href, raw: a.getAttribute('href') || ''});
})"""

FILL = r"""((n, text) => {
  const got = __el(n);
  if (got.error) return got;
  const el = got.el, tag = el.tagName, said = __say(el);
  const auto = (el.getAttribute('autocomplete') || '').toLowerCase();
  if (el.type === 'password' || /password|one-time-code|cc-/.test(auto)) return Object.assign(said, {error: '这是填密码、验证码或银行卡的地方，插件不填：请用户自己在浏览器窗口里输入，填好后告诉你。'});
  if (el.disabled || el.readOnly) return Object.assign(said, {error: '这个输入框现在不能填。'});
  el.scrollIntoView({block: 'center', inline: 'center', behavior: 'instant'});
  const changed = () => { el.dispatchEvent(new Event('input', {bubbles: true})); el.dispatchEvent(new Event('change', {bubbles: true})); };
  if (tag === 'SELECT') {
    const want = text.replace(/\s+/g, ' ').trim().toLowerCase();
    const options = Array.from(el.options);
    const same = (o) => o.text.replace(/\s+/g, ' ').trim().toLowerCase() === want || o.value.toLowerCase() === want;
    const option = options.find(same) || options.find(o => o.text.toLowerCase().includes(want));
    if (!option) return Object.assign(said, {error: '下拉框里没有「' + text + '」。有：' + options.slice(0, 30).map(o => o.text.trim()).join(' / ')});
    el.value = option.value; changed();
    return Object.assign(said, {done: '选了「' + option.text.trim() + '」'});
  }
  if (tag === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) return Object.assign(said, {error: '勾选框和单选框用 browser_click 点。'});
  if (tag === 'INPUT' && el.type === 'file') return Object.assign(said, {error: '这里要选一个文件，插件不上传文件：请用户自己在浏览器窗口里选。'});
  el.focus();
  if (tag === 'INPUT' || tag === 'TEXTAREA') {
    // 经过原型上的 setter：React 这类框架只认这样写进去的值。
    const proto = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, text); changed();
    return Object.assign(said, {done: '填好了', value: el.value});
  }
  if (el.isContentEditable) {
    const range = document.createRange(); range.selectNodeContents(el);
    const picked = getSelection(); picked.removeAllRanges(); picked.addRange(range);
    return Object.assign(said, {insert: true});
  }
  return Object.assign(said, {error: '编号 ' + n + ' 不是能填字的地方。'});
})"""



def within(script, *args):
    """在页面里调用上面的一段脚本。包在一个函数里：直接写在最外层的 const 会留在页面上，第二次就重名了。"""
    return "(() => { %s\nreturn %s(%s); })()" % (FIND, script, ", ".join(json.dumps(arg, ensure_ascii=False) for arg in args))


# 遇到人机验证时交代给助手的话。
HUMAN = "插件不点、不填、不绕过人机验证：到这里停下，请用户在那个浏览器窗口里自己把它做完（要让他们看到是哪一页，用 browser_screenshot），这个标签页留着别关。用户说做完了，再用 browser_read 读这一页，验证不在了才接着做。"

STEADY = "[location.href, document.readyState, document.body ? document.body.innerText.length : 0].join(' ')"


# ---------------------------------------------------------------------------------------------------------------
# 下载的 PDF 是不是要的那一篇

# 只为核对读一份 PDF：前两页上的字、文件自己说的题目和 DOI。标准库里没有读 PDF 的东西，这里只认核对用得着的那些；
# 加密的、扫描的、字体没有说明自己是什么字的读不出来，那就是「没能核对」，不是「对不上」。
PDF_LIMIT = 80 * 1024 * 1024
STREAM_LIMIT = 8 * 1024 * 1024
REF = re.compile(rb"\s*(\d+)\s+\d+\s+R\b")
SHOWN = re.compile(rb"/([^\s/<>\[\]()]+)\s+[-\d.]+\s+Tf\b|\(((?:[^\\()]|\\.|\((?:[^\\()]|\\.)*\))*)\)|<([0-9A-Fa-f\s]*)>|/([^\s/<>\[\]()]+)\s+Do\b|(-\d{3,}(?:\.\d+)?)(?=\s*[(<])|\b(T\*|T[dDm]|ET)\b", re.S)
ESCAPED = re.compile(rb"\\([0-7]{1,3}|\r\n|.)", re.S)


class Pdf:
    def __init__(self, data):
        self.data, self.objects = data, {}
        begins, at = re.compile(rb"(?<!\d)(\d{1,9})\s+\d{1,5}\s+obj\b"), 0
        ends = re.compile(rb"\bendobj\b|\bstream(\r\n|\n|\r)")
        while True:
            begun = begins.search(data, at)
            ended = begun and ends.search(data, begun.end())
            if not ended:
                break
            head, body, at = data[begun.end():ended.start()], None, ended.end()
            if ended.group(1):
                size = re.search(rb"/Length\s+(\d+)(?!\s+\d+\s+R)", head)
                stop = ended.end() + int(size.group(1)) if size else -1
                if stop < 0 or not data[stop:stop + 12].strip().startswith(b"endstr"):
                    stop = data.find(b"endstream", ended.end())
                stop = len(data) if stop < 0 else stop
                body, at = (ended.end(), stop), stop
            self.objects[int(begun.group(1))] = (head, body)
        self.locked = any(b"/Encrypt" in part for part in [data[-4096:], data[:4096]] + [head for head, body in self.objects.values() if b"/XRef" in head]) or bool(re.search(rb"trailer\s*<<[^>]*/Encrypt", data))
        # 压在一起的小对象。
        for head, body in list(self.objects.values()):
            if body and re.search(rb"/Type\s*/ObjStm\b", head):
                text, first = self.stream(head, body), re.search(rb"/First\s+(\d+)", head)
                if not first:
                    continue
                first = int(first.group(1))
                table = [int(number) for number in re.findall(rb"\d+", text[:first])]
                places = list(zip(table[::2], table[1::2]))
                for i, (number, offset) in enumerate(places):
                    end = first + places[i + 1][1] if i + 1 < len(places) else len(text)
                    self.objects.setdefault(number, (text[first + offset:end], None))

    def stream(self, head, body):
        if not body:
            return b""
        raw = self.data[body[0]:body[1]]
        filters = re.search(rb"/Filter\s*(\[[^\]]*\]|/\w+)", head)
        if not filters:
            return raw[:STREAM_LIMIT]
        if re.findall(rb"/(\w+)", filters.group(1)) not in ([b"FlateDecode"], [b"Fl"]):
            return b""
        try:
            return zlib.decompressobj().decompress(raw, STREAM_LIMIT)
        except zlib.error:
            return b""

    def value(self, head, key):
        """字典里一个键的值：（它的字，它的流）。值是另一个对象时，是那个对象。"""
        found = re.search(rb"/" + key + rb"(?![\w.+-])\s*", head)
        if not found:
            return b"", None
        rest = head[found.end():]
        ref = REF.match(rest)
        if ref:
            return self.objects.get(int(ref.group(1)), (b"", None))
        if rest.startswith(b"<<"):
            depth = 0
            for mark in re.finditer(rb"<<|>>", rest):
                depth += 1 if mark.group() == b"<<" else -1
                if depth == 0:
                    return rest[:mark.end()], None
        if rest.startswith(b"["):
            return rest[:rest.find(b"]") + 1], None
        return rest, None

    def pages(self, most=2):
        """前几页：（这一页的字典，它用的资源）。"""
        found, seen = [], set()

        def walk(number, resources):
            if len(found) >= most or number in seen or len(seen) > 5000:
                return
            seen.add(number)
            head = self.objects.get(number, (b"", None))[0]
            resources = self.value(head, b"Resources")[0] or resources
            kids = self.value(head, b"Kids")[0]
            if kids:
                for kid in REF.finditer(kids):
                    walk(int(kid.group(1)), resources)
            elif re.search(rb"/Type\s*/Page\b", head):
                found.append((head, resources))

        for head, _ in list(self.objects.values()):
            root = re.search(rb"/Type\s*/Catalog\b", head) and re.search(rb"/Pages" + REF.pattern, head)
            if root:
                walk(int(root.group(1)), b"")
        if not found:
            found = [(head, self.value(head, b"Resources")[0]) for _, (head, _) in sorted(self.objects.items()) if re.search(rb"/Type\s*/Page\b", head)][:most]
        return found

    def fonts(self, resources):
        fonts = {}
        for name, number in re.findall(rb"/([^\s/<>\[\]()]+)\s+(\d+)\s+\d+\s+R", self.value(resources, b"Font")[0]):
            head = self.objects.get(int(number), (b"", None))[0]
            given = self.value(head, b"ToUnicode")
            if given[1]:
                fonts[name] = letters(self.stream(*given))
            else:
                # 没有说明的：普通字体按西文读，按字形编号的读不了。
                fonts[name] = None if re.search(rb"/Type0\b", head) else (1, None)
        return fonts

    def shown(self, content, resources, depth=0):
        """一段页面内容里写出来的字。"""
        fonts, font, out = self.fonts(resources), (1, None), []
        for name, literal, coded, form, gap, move in SHOWN.findall(content):
            if name:
                font = fonts.get(name, (1, None))
            elif form:
                inner = re.search(rb"/" + re.escape(form) + REF.pattern, self.value(resources, b"XObject")[0])
                head, body = self.objects.get(int(inner.group(1)), (b"", None)) if inner else (b"", None)
                if depth < 3 and re.search(rb"/Subtype\s*/Form\b", head):
                    out.append(" " + self.shown(self.stream(head, body), self.value(head, b"Resources")[0] or resources, depth + 1) + " ")
            elif gap or move:
                out.append(" ")
            elif font:
                out.append(spelled(unescaped(literal) if literal else unhexed(coded), font))
        return "".join(out)

    def text(self):
        said = []
        for head, resources in self.pages():
            given = self.value(head, b"Contents")
            parts = [given] if given[1] else [self.objects.get(int(ref.group(1)), (b"", None)) for ref in REF.finditer(given[0])]
            said.append(self.shown(b"\n".join(self.stream(*part) for part in parts), resources))
        return "\n".join(said)

    def about(self):
        """文件自己说的：题目、DOI 所在的那些字（文档信息、XMP），和第一页上的链接。"""
        said = []
        for head, body in self.objects.values():
            if body and re.search(rb"/Subtype\s*/XML\b", head) and re.search(rb"/Type\s*/Metadata\b", head):
                xmp = self.stream(head, body)
                # 图片也可以带着自己的 XMP：里面没有文献的 DOI 和题目，读了也不碍事。
                said.append(html.unescape(re.sub(r"<[^>]*>", " ", xmp.decode("utf-8", "replace"))) + " " + " ".join(re.findall(r'="([^"]*)"', xmp.decode("utf-8", "replace"))))
        if not self.locked:
            for number in re.findall(rb"/Info\s+(\d+)\s+\d+\s+R", self.data[-4096:] + self.data[:4096] + b" ".join(head for head, _ in self.objects.values() if b"/XRef" in head)):
                head = self.objects.get(int(number), (b"", None))[0]
                for literal, coded in re.findall(rb"\(((?:[^\\()]|\\.|\((?:[^\\()]|\\.)*\))*)\)|<([0-9A-Fa-f\s]+)>", head):
                    raw = unescaped(literal) if literal else unhexed(coded)
                    said.append(raw[2:].decode("utf-16-be", "replace") if raw[:2] == b"\xfe\xff" else raw.decode("latin-1"))
            for head, _ in self.pages(1):
                notes = self.value(head, b"Annots")[0]
                for part in [notes] + [self.objects.get(int(ref.group(1)), (b"", None))[0] for ref in REF.finditer(notes)]:
                    action = self.value(part, b"A")[0] or part
                    said += [urllib.parse.unquote(unescaped(link).decode("latin-1")) for link in re.findall(rb"/URI\s*\(((?:[^\\()]|\\.)*)\)", action)]
        return "\n".join(said)


def unescaped(literal):
    plain_ones = {b"n": b"\n", b"r": b"\r", b"t": b"\t", b"b": b"", b"f": b"", b"\n": b"", b"\r": b"", b"\r\n": b""}
    return ESCAPED.sub(lambda m: bytes([int(m.group(1), 8) & 255]) if m.group(1)[:1].isdigit() and m.group(1)[:1] < b"8" else plain_ones.get(m.group(1), m.group(1)), literal)


def unhexed(coded):
    digits = re.sub(rb"\s", b"", coded)
    return bytes.fromhex((digits + b"0" * (len(digits) % 2)).decode("ascii"))


def letters(cmap):
    """字体里编号对应的字（ToUnicode）：（一个编号几个字节，{编号: 字}）。"""
    def said(code):
        return unhexed(code).decode("utf-16-be", "replace")

    table, wide = {}, 1
    for block in re.findall(rb"beginbfchar(.*?)endbfchar", cmap, re.S):
        for code, to in re.findall(rb"<([0-9A-Fa-f\s]+)>\s*<([0-9A-Fa-f\s]*)>", block):
            wide = max(wide, len(unhexed(code)))
            table[int.from_bytes(unhexed(code), "big")] = said(to)
    for block in re.findall(rb"beginbfrange(.*?)endbfrange", cmap, re.S):
        for low, high, to, many in re.findall(rb"<([0-9A-Fa-f\s]+)>\s*<([0-9A-Fa-f\s]+)>\s*(?:<([0-9A-Fa-f\s]*)>|\[([^\]]*)\])", block):
            wide = max(wide, len(unhexed(low)))
            begin, end = int.from_bytes(unhexed(low), "big"), int.from_bytes(unhexed(high), "big")
            listed = [said(code) for code in re.findall(rb"<([0-9A-Fa-f\s]*)>", many)]
            first = said(to) if to else ""
            for i in range(min(end - begin + 1, 65536)):
                if many:
                    if i < len(listed):
                        table[begin + i] = listed[i]
                elif first and ord(first[-1]) + i < 0x110000:
                    table[begin + i] = first[:-1] + chr(ord(first[-1]) + i)
    return wide, table


def spelled(raw, font):
    wide, table = font
    if table is None:
        return raw.decode("cp1252", "replace")
    return "".join(table.get(int.from_bytes(raw[i:i + wide], "big"), "") for i in range(0, len(raw), wide))


def squeezed(text):
    """只留字母、数字和汉字，连在一起：断行、连字、空格和重音不碍事。"""
    text = unicodedata.normalize("NFKD", str(text or "")).lower()
    return "".join(letter for letter in text if letter.isalnum())


def holds_doi(text, doi):
    """这段字里有没有这个 DOI。它后面还跟着数字的是另一个更长的 DOI。"""
    return bool(doi) and bool(re.search(re.escape(re.sub(r"\s", "", doi).lower()) + r"(?!\d)", re.sub(r"\s", "", text).lower()))


def telling(title):
    """题目够不够长，能凭它认出一篇文献：「Deep learning」这样的，同一个领域的哪一篇里都有。"""
    whole = squeezed(title)
    return len(whole) >= (8 if re.search(r"[\u4e00-\u9fff]", whole) else 24)


def holds_title(text, title):
    """这段字里有没有这个题目：相邻的两个词（汉字是相邻的四个字）连着出现的够多。只看单个的词，同一个领域的另一篇也有。"""
    title = re.sub(r"<[^>]*>", "", html.unescape(str(title or "")))
    text, whole = squeezed(text), squeezed(title)
    if telling(title) and whole in text:
        return True
    if re.search(r"[\u4e00-\u9fff]", whole):
        pairs = [whole[i:i + 4] for i in range(len(whole) - 3)]
    else:
        words = [squeezed(word) for word in re.findall(r"\w+", title)]
        pairs = [a + b for a, b in zip(words, words[1:])]
    return len(pairs) >= 4 and sum(pair in text for pair in pairs) >= 0.7 * len(pairs)


def legible(text):
    """读出来的是不是真的字：不说明编码的字体读出来是乱的，那不能拿来说「对不上」。"""
    joined = squeezed(text)
    if len(re.findall(r"[\u3040-\u30ff\u4e00-\u9fff\uac00-\ud7af]", joined)) >= 100:
        return True
    return len(joined) >= 400 and sum(joined.count(part) >= 2 for part in ("the", "and", "tion", "ing", "ment", "der", "que", "ent")) >= 4


# 出版商给补充材料起的网址和文件名。
SUPPLEMENT = re.compile(r"suppl?_?file|suppdata|supporting[-_ ]?info|supplement|[-_]mmc\d|_moesm\d|[-_]si[-_]?\d*\.pdf", re.I)


def doi_in(url):
    """网址里写着的 DOI，没有就是空的。"""
    found = re.search(r"10\.\d{4,9}/[^\s?#&]+", urllib.parse.unquote(url))
    return re.sub(r"(/(full|abstract|pdf|epdf|html?)|\.(pdf|full|html?))+$", "", found.group(0), flags=re.I) if found else ""


def checked(path, url, paper):
    """下载的这份 PDF 是不是最近打开的那一篇，说给助手。没有可以对照的文献时是空的。"""
    doi, title = str(paper.get("doi") or ""), str(paper.get("title") or "")
    if not doi and not title:
        return ""
    which = "%s%s" % ("《%s》" % title[:120] if title else "", ("（DOI %s）" if title else "DOI %s") % doi if doi else "")
    try:
        if os.path.getsize(path) > PDF_LIMIT:
            raise ValueError
        with open(path, "rb") as file:
            pdf = Pdf(file.read())
        about, text = pdf.about(), "" if pdf.locked else pdf.text()
    except Exception:
        # 写坏了的 PDF 什么样的都有：读不了就是没能核对，不能让这次下载也跟着没了。
        about, text = "", ""
    opening = re.sub(r"\s+", " ", text).strip()
    if SUPPLEMENT.search(urllib.parse.unquote(url)) or SUPPLEMENT.search(os.path.basename(path)) or re.match(r"(supplementa(ry|l)|supporting) (information|material|data|figure|table|method|appendi|text)|补充材料", opening, re.I):
        return "核对：它看着是%s的补充材料，不是正文。要的是全文时不要用它，回到文章页找正文的 PDF。" % which
    for said in (about, text):
        if holds_doi(said, doi):
            return "核对过了：文件里写着这篇文献的 DOI，是%s。" % which
        if holds_title(said, title):
            return "核对过了：文件里的题目对得上，是%s。" % which
    if title and not telling(title) and squeezed(title) in squeezed(text):
        return "没能核对：前两页里有%s的题目，但题目太短，别的文章里也会有这几个字，文件里又没有找到它的 DOI。它的开头是「%s」，自己看看是不是这一篇，拿不准时问用户。" % (which, opening[:160])
    if title and legible(text):
        return "核对没有通过：前两页里没有找到%s的%s。它的开头是「%s」。先不要用 import_pdf 把它附到这篇文献上：回到文章页看看是不是下载错了（期刊的宣传页、整期目录、别的文章）；拿不准时把文件的路径和这里说的告诉用户，由他打开看了再定。你要的本来就是另一篇时，按那一篇的题目自己对一下。" % (which, " DOI 和题目" if doi else "题目", opening[:160])
    return "没能核对：这份 PDF 的字读不出来（扫描的、加密的，或字体没有说明），不知道是不是%s。导入前请用户打开看一眼，或导入后看读出的题目对不对。" % which


# ---------------------------------------------------------------------------------------------------------------
# 浏览器、标签页


def plain(text):
    return re.sub(r"\s+", " ", str(text or "")).strip().lower()


def size_said(count):
    if count >= 1024 * 1024:
        return "%.1f MB" % (count / 1024 / 1024)
    return "%d KB" % max(1, count // 1024)


class Browser:
    def __init__(self, launch=True):
        self.lock = Lock()
        self.config = load(CONFIG)
        self.profile = profile_dir(self.config)
        found = running(self.profile)
        self.started = False
        if not found:
            if not launch:
                raise Failure("浏览器没有在运行。")
            found, self.started = start(self.config), True
        port, self.version = found
        endpoint = self.version.get("webSocketDebuggerUrl", "")
        self.cdp = Cdp(port, "/" + endpoint.split("/", 3)[-1] if endpoint else "/devtools/browser")
        self.state = load(STATE)
        self.said = []
        # 浏览器只在启动时定下走哪个代理：记下这一次的，之后设置变了就说一声，不替用户关窗口。
        wanted = os.environ.get("WISP_FULLTEXT_PROXY")
        proxy = proxy_args(extra_args(self.config), wanted or "")
        if self.started:
            self.state["proxy"] = proxy
        elif wanted is not None and self.state.get("proxy", []) != proxy:
            self.said.append("注意：这个浏览器窗口是按另一种代理设置启动的（当时：%s；Wisp Study 现在的设置：%s），网站看到的 IP 可能不是用户想要的。请用户关掉这个浏览器窗口：下一次调用会按现在的设置重新打开，标签页和登录接着上次的。" % (proxy_said(self.state.get("proxy", [])), proxy_said(proxy)))
        self.watching = False
        self.previous = None

    # 标签页在浏览器里的名字是一长串，给助手的是小的整数，一个标签页活着的时候不变。
    def pages(self):
        targets = self.cdp.call("Target.getTargets").get("targetInfos", [])
        pages = [target for target in targets if target.get("type") == "page" and not target.get("url", "").startswith(("devtools://", "chrome-extension://"))]
        numbers = self.state.get("tabs") if isinstance(self.state.get("tabs"), dict) else {}
        numbers = {target: number for target, number in numbers.items() if any(page["targetId"] == target for page in pages)}
        for page in pages:
            if page["targetId"] not in numbers:
                numbers[page["targetId"]] = max(list(numbers.values()) + [0]) + 1
        self.state["tabs"] = numbers
        # 用过的标签页，最近的在前：正在用的那个关掉了，回到上一个用过的，而不是随便哪一个。
        used = [target for target in self.state.get("used") or [] if target in numbers]
        self.state["used"] = used
        if self.state.get("current") not in numbers:
            self.state["current"] = used[0] if used else None
        return sorted(pages, key=lambda page: numbers[page["targetId"]])

    def number(self, target):
        return self.state.get("tabs", {}).get(target, 0)

    def page(self, tab=None, new=False):
        """要操作的标签页：指定的那个，否则是上次用的那个；一个都没有时开一个。"""
        pages = self.pages()
        target = None
        if tab not in (None, ""):
            try:
                wanted = int(tab)
            except (TypeError, ValueError):
                raise Failure("tab 要写标签页的编号（browser_tabs 列出的数字）。")
            target = next((page["targetId"] for page in pages if self.number(page["targetId"]) == wanted), None)
            if not target:
                raise Failure("没有编号为 %d 的标签页。现在有：%s" % (wanted, "、".join(str(self.number(page["targetId"])) for page in pages) or "无"))
        elif not new:
            target = self.state.get("current") or (pages[0]["targetId"] if pages else None)
        made = not target
        self.previous = self.state.get("current")
        if made:
            target = self.cdp.call("Target.createTarget", {"url": "about:blank"})["targetId"]
            self.pages()
        page = self.use(target)
        page.made = made
        return page

    def use(self, target):
        changed = self.state.get("current") != target
        self.state["current"] = target
        self.state["used"] = [target] + [other for other in self.state.get("used") or [] if other != target]
        page = Page(self, target)
        # 换了标签页时把它翻到前面：用户看着这个窗口时，看到的就是助手在做的那一页。
        if changed:
            try:
                self.cdp.call("Target.activateTarget", {"targetId": target})
            except Failure:
                pass
        return page

    def watch(self):
        """这次调用里开始的下载都落到工作文件夹，并且告诉我们。"""
        os.makedirs(DOWNLOADS, exist_ok=True)
        try:
            self.cdp.call("Browser.setDownloadBehavior", {"behavior": "allowAndName", "downloadPath": DOWNLOADS, "eventsEnabled": True})
            self.watching = True
        except Failure:
            self.watching = False

    def downloads(self, wait=0.0):
        """这次调用里开始的下载：等它们下完，起个像样的名字，说给助手。wait 是没有下载时再等多久。"""
        if not self.watching:
            return []
        begun, deadline = {}, time.time() + wait
        while True:
            for event in self.cdp.take("Browser.downloadWillBegin"):
                begun[event.get("guid", "")] = event
            if begun or time.time() >= deadline:
                break
            self.cdp.pump(0.2)
        files = []
        for guid, event in begun.items():
            state, path, deadline = "inProgress", "", time.time() + DOWNLOAD_WAIT
            while state == "inProgress" and time.time() < deadline:
                for progress in self.cdp.take("Browser.downloadProgress"):
                    if progress.get("guid") == guid:
                        state, path = progress.get("state", state), progress.get("filePath") or path
                if state == "inProgress":
                    self.cdp.pump(0.3)
            files.append(self.keep(guid, event, state, path))
        return files

    def keep(self, guid, event, state, path):
        source = path if path and os.path.isfile(path) else os.path.join(DOWNLOADS, guid)
        url = event.get("url", "")
        if state != "completed" or not os.path.isfile(source):
            why = "被取消了" if state == "canceled" else "%d 秒内没有下完" % DOWNLOAD_WAIT
            return "下载%s：%s" % (why, url)
        with open(source, "rb") as file:
            head = file.read(2048)
        name = re.sub(r'[\\/:*?"<>|\x00-\x1f]', "_", os.path.basename(str(event.get("suggestedFilename") or "")).strip()).strip(". ")[:120] or "download"
        stem, dot, ending = name.rpartition(".")
        ending = ending.lower() if dot else ""
        kind = "PDF" if b"%PDF-" in head[:1024] else ("网页" if head.lstrip()[:1] == b"<" else (ending.upper() or "文件"))
        if kind == "PDF" and ending != "pdf":
            name, stem, ending = name + ".pdf", name, "pdf"
        program = head[:2] == b"MZ" or head[:4] in (b"\x7fELF", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xfe\xed\xfa\xcf")
        if ending in REFUSED or program:
            os.remove(source)
            return "页面想下载一个能运行的文件（%s），没有保留：%s" % (name, url)
        stem = stem if dot else name
        target, n = os.path.join(DOWNLOADS, name), 1
        while os.path.exists(target):
            n += 1
            target = os.path.join(DOWNLOADS, "%s-%d%s" % (stem, n, "." + ending if ending else ""))
        os.replace(source, target)
        said = "下载了文件：%s（%s，%s）。" % (target, kind, size_said(os.path.getsize(target)))
        if kind == "PDF":
            said += "要把它放进文献库，用 import_pdf：path 填这个路径，是已有文献的全文时带上 paperId。"
            about = checked(target, url, self.state.get("paper") or {})
            if about:
                said += "\n" + about
        elif kind == "网页":
            said += "它是一个网页而不是 PDF，多半是登录页或验证页，不要当全文导入。"
        return said

    def close(self):
        save(STATE, self.state)


class Page:
    def __init__(self, browser, target):
        self.browser, self.cdp, self.target = browser, browser.cdp, target
        self.session = self.cdp.call("Target.attachToTarget", {"targetId": target, "flatten": True})["sessionId"]
        self.aborted, self.made = False, False
        self.call("Page.enable")
        # 窗口被别的窗口挡着时，页面会以为自己在后台：不加载、不响应。让它当自己在前面。
        try:
            self.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
        except Failure:
            pass

    def call(self, method, params=None, timeout=30):
        return self.cdp.call(method, params, self.session, timeout)

    def js(self, expression, timeout=30, repl=False):
        params = {"expression": expression, "awaitPromise": True, "returnByValue": True, "userGesture": True}
        if repl:
            params["replMode"] = True
        answer = self.call("Runtime.evaluate", params, timeout)
        problem = answer.get("exceptionDetails")
        if problem:
            thrown = problem.get("exception", {})
            raise Failure("页面里的脚本出错了：%s" % (thrown.get("description") or thrown.get("value") or problem.get("text") or "未知错误"))
        return answer.get("result", {}).get("value")

    def settle(self, limit=15.0, first=0.4):
        """等页面安定下来：加载完了，网址和文字的多少连着两次没有变。等到了是 True。"""
        self.cdp.pump(first)
        deadline, calm, last = time.time() + limit, 0, None
        while time.time() < deadline:
            try:
                now = self.js(STEADY, timeout=5)
            except Failure:
                # 正在换页面，原来的页面没了。
                calm, last = 0, None
                self.cdp.pump(0.3)
                continue
            calm = calm + 1 if now == last and " complete " in now else 0
            if calm >= 2:
                return True
            last = now
            self.cdp.pump(0.3)
        return False

    def front(self):
        try:
            self.call("Page.bringToFront", timeout=5)
        except Failure:
            pass

    def snapshot(self):
        for attempt in range(3):
            try:
                return self.js(SNAPSHOT, timeout=20)
            except Failure:
                if attempt == 2:
                    raise
                self.cdp.pump(0.5)

    def access(self):
        """这一页是哪篇文献、给不给看全文（ACCESS）。读不到时是空的。"""
        try:
            return self.js(ACCESS.replace("__NOTES__", json.dumps(str(self.browser.config.get("notes") or ""), ensure_ascii=False)), timeout=10) or {}
        except Failure:
            return {}

    def trail(self):
        """这个标签页走到现在经过的网址，最后一个是现在这一页。"""
        try:
            kept = self.call("Page.getNavigationHistory", timeout=5)
            return [entry.get("url", "") for entry in kept.get("entries", [])[: kept.get("currentIndex", -1) + 1]]
        except Failure:
            return []

    def gate(self):
        """这一页是不是人机验证：{"wall": 整页都是, "captcha": 页面里嵌着一个}，说的是它的名字。"""
        try:
            return self.js(GATE, timeout=5) or {}
        except Failure:
            return {}

    def guard(self):
        """整页是人机验证时，不点、不填、不运行脚本。"""
        wall = self.gate().get("wall")
        if wall:
            raise Failure("标签页 %d 现在是一页人机验证（%s），这一步没有做。%s" % (self.browser.number(self.target), wall, HUMAN))

    def goto(self, url, referrer=None):
        """去一个网址。返回要说的话：打不开的原因、服务器的状态。"""
        self.call("Network.enable")
        params = {"url": url}
        if referrer:
            params["referrer"] = referrer
        answer = self.call("Page.navigate", params, timeout=60)
        error = answer.get("errorText", "")
        # 变成了下载的网址，浏览器说它「中断了」，页面留在原地。
        self.aborted = error == "net::ERR_ABORTED"
        self.settle(limit=25.0)
        said = []
        if error and not self.aborted:
            said.append("这个网址打不开：%s" % error)
        frame = answer.get("frameId")
        for response in self.cdp.take("Network.responseReceived", self.session):
            status = response.get("response", {}).get("status", 0)
            if response.get("type") == "Document" and response.get("frameId") == frame and status >= 400:
                said.append("服务器回答 HTTP %d。" % status)
        try:
            self.call("Network.disable")
        except Failure:
            pass
        return said


# ---------------------------------------------------------------------------------------------------------------
# 把一页说给助手


def window(text, start, most, find):
    """一页文字里交给助手的那一段，和一句说明它是哪一段的话。"""
    if find:
        lines, wanted = text.split("\n"), plain(find)
        hits = [i for i, line in enumerate(lines) if wanted in plain(line)]
        if not hits:
            return "", "这一页里没有找到「%s」。" % find
        keep = sorted({j for i in hits for j in range(max(0, i - 2), min(len(lines), i + 3))})
        out, last = [], None
        for j in keep:
            if last is not None and j != last + 1:
                out.append("…")
            out.append(lines[j])
            last = j
        found = "\n".join(out)
        note = "含「%s」的有 %d 行，连同前后各两行。" % (find, len(hits))
        if len(found) > most:
            found, note = found[:most], note + "太多了，只给了前 %d 个字，把 find 写得更具体些。" % most
        return found, note
    total = len(text)
    start = max(0, min(int(start or 0), total))
    end = min(total, start + most)
    # 在行尾断开。
    if end < total:
        cut = text.rfind("\n", start, end)
        if cut > start + most // 2:
            end = cut
    note = ""
    if start > 0 or end < total:
        note = "这一页共 %d 个字，这里是第 %d 到 %d 个。" % (total, start, end)
        if end < total:
            note += "后面还有：用 browser_read 的 start=%d 接着读，或用 find 只看含某些字的行。" % end
    return text[start:end], note


def tab_lines(browser, pages):
    lines = []
    for page in pages:
        mark = "*" if page["targetId"] == browser.state.get("current") else " "
        lines.append("%s 标签页 %d · %s\n    %s" % (mark, browser.number(page["targetId"]), page.get("title") or "（没有标题）", page.get("url", "")))
    return lines


# 学校的统一登录常用的域名开头和路径。出版商和各家联盟中转登录的网站不是学校的。
SIGN_IN_HOST = re.compile(r"^(idp|sso|cas|ids?|iam|uis|login|auth|authserver|passport)\d*\.", re.I)
SIGN_IN_PATH = re.compile(r"/(idp|cas|adfs|authserver|saml2?|shibboleth)(/|$)", re.I)
RELAYS = {"openathens.net", "seamlessaccess.org", "liblynx.com", "semcs.net", "atypon.com", "elsevier.com", "sciencedirect.com", "doi.org"}


def domain(url):
    """一个网址是谁家的：www.a.com 和 sso.a.com 都是 a.com，lib.b.edu.cn 是 b.edu.cn。"""
    host = (urllib.parse.urlsplit(url).hostname or "").lower()
    if re.match(r"^[\d.]+$", host) or "." not in host:
        return host
    labels = host.split(".")
    return ".".join(labels[-3:] if len(labels[-1]) == 2 and labels[-2] in ("com", "edu", "ac", "org", "net", "gov", "co") else labels[-2:])


def bare(url):
    return re.sub(r"^https?://(www\.)?", "", url.split("#")[0].split("?")[0], flags=re.I).rstrip("/").lower()


def signed_in(trail, paper):
    """从这篇文献的页面出发，去过学校的登录页，又回到了别的网站：是哪个登录页，没有就是空的。"""
    if len(trail) < 3 or not paper:
        return ""
    doi, home = str(paper.get("doi") or "").lower(), bare(str(paper.get("url") or ""))
    begun = next((i for i, url in enumerate(trail) if (doi and doi in urllib.parse.unquote(url).lower()) or (home and bare(url) == home)), None)
    if begun is None:
        return ""
    ours = {domain(trail[-1]), domain(trail[begun]), domain(str(paper.get("url") or ""))}
    for url in reversed(trail[begun + 1:-1]):
        parts = urllib.parse.urlsplit(url)
        if domain(url) not in ours | RELAYS and (SIGN_IN_HOST.match(parts.hostname or "") or SIGN_IN_PATH.search(parts.path)):
            return parts.hostname or ""
    return ""


def unsubscribed(page, access, paper):
    """学校多半没有订这一篇的证据，说成一句话；没有把握时是空的。"""
    if access.get("secret") or access.get("open"):
        return ""
    if access.get("told"):
        return "页面上写着「%s」" % access["told"]
    if access.get("wall") and access.get("named"):
        return "网站已经认出了机构「%s」，这一页却仍然要购买（「%s」）" % (access["named"], access["wall"])
    if access.get("wall") or access.get("chooser"):
        school = signed_in(page.trail(), paper)
        if school:
            return "在学校的登录页（%s）登录过又回来了，网站却%s" % (school, "仍然要购买（「%s」）" % access["wall"] if access.get("wall") else "又让选一遍学校")
    return ""


UNSUBSCRIBED = "学校多半没有订阅这一篇：%s。到这里停下：不要再走一遍机构登录，也不要请用户再登录一次。把这个结论和依据告诉用户，由他决定要不要走别的途径（文献求助、图书馆的文献传递、向作者要）。网站认出的机构不是用户的学校时，是网络的问题（多半走了代理），照实说。页面上明明有这一篇的 PDF 链接时可以试一次。"


def report(browser, page, lead=(), start=0, most=PAGE_CHARS, find=None):
    seen = page.snapshot() or {}
    # Cloudflare 的那一页常常几秒钟就自己过去了：等一等，过去了读的就是真正的页面。
    if (seen.get("gate") or {}).get("wall") == "Cloudflare":
        deadline = time.time() + 8
        while time.time() < deadline and page.gate().get("wall"):
            page.cdp.pump(0.5)
        if time.time() < deadline:
            page.settle(limit=10.0)
        seen = page.snapshot() or {}
    gate = seen.get("gate") or {}
    lines = list(lead) + list(browser.said)
    if browser.cdp.dialogs:
        lines.append("页面弹出了对话框，已按「确定」：%s" % "；".join(browser.cdp.dialogs))
    lines.append("标签页 %d · %s" % (browser.number(page.target), seen.get("title") or "（没有标题）"))
    lines.append(seen.get("url", ""))
    if seen.get("ready") != "complete":
        lines.append("（页面还在加载，过一会儿用 browser_read 再读）")
    body, note = window(seen.get("text", ""), start, most, find)
    lines.append("————")
    lines.append(body if body else ("（这一页没有文字）" if not find else ""))
    lines.append("————")
    if note:
        lines.append(note)
    if not find:
        lines.append("带编号 [n] 的是能点、能填的元素，共 %d 个；编号以这次读到的为准。" % seen.get("refs", 0))
    if not gate.get("wall"):
        access = page.access()
        # 记住这是哪一篇：之后下载的 PDF 拿它来核对，登录转了一圈回来也知道是为了哪一篇。
        if access.get("doi") or access.get("title"):
            browser.state["paper"] = {"doi": access.get("doi", ""), "title": access.get("title", ""), "url": seen.get("url", ""), "at": time.time()}
        why = unsubscribed(page, access, browser.state.get("paper") or {}) if seen.get("ready") == "complete" else ""
        if why:
            lines.append(UNSUBSCRIBED % why)
    if gate.get("wall"):
        lines.append("这一页是人机验证（%s）。%s" % (gate["wall"], HUMAN))
    elif gate.get("captcha"):
        lines.append("这一页里有一个人机验证（%s）：那一步请用户自己在浏览器窗口里做，插件不点它。" % gate["captcha"])
    # 标签页越开越多时说一声：页面里的脚本关不掉标签页，助手得知道有别的办法。
    others = [browser.number(other["targetId"]) for other in browser.pages() if other["targetId"] != page.target]
    if len(others) >= PILE:
        lines.append("窗口里另有 %d 个标签页开着（编号 %s）：已经用完的用 browser_close 关掉。" % (len(others), "、".join(str(number) for number in others)))
    print("\n".join(line for line in lines if line != ""))


def number_of(args, name="ref"):
    try:
        return int(str(args.get(name)).strip().strip("[]"))
    except (TypeError, ValueError):
        raise Failure("%s 要写元素的编号：页面文字里 [n] 的那个数字。" % name)


def address(text):
    """助手给的网址：DOI 当作 doi.org 的地址，没有写协议的补上 https，只去网页。"""
    url = str(text or "").strip()
    if not url:
        raise Failure("url 是空的。")
    if re.match(r"^(doi:\s*)?10\.\d{4,9}/\S+$", url, re.I):
        url = "https://doi.org/" + re.sub(r"^doi:\s*", "", url, flags=re.I)
    if url == "about:blank":
        return url
    if not re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:(?!\d)", url):
        # 没写协议的：本机和按数字写的地址多半是内网里没有证书的服务，其余的用 https。
        local = re.match(r"^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(/|$)", url, re.I)
        url = ("http://" if local else "https://") + url
    if not re.match(r"^https?://", url, re.I):
        raise Failure("只能打开 http 和 https 的网址：%s" % url)
    return url


def notes(browser):
    said = str(browser.config.get("notes") or "").strip()
    return ["用户对这个浏览器的说明：%s" % said[:2000]] if said else []


def after(browser, page, lead, before):
    """点了、填了、去了一个网址之后：有没有开新的标签页，有没有下载，然后把页面说给助手。"""
    fresh = [target for target in browser.pages() if target["targetId"] not in before]
    files = browser.downloads()
    lead = list(lead) + files
    if fresh:
        newest = fresh[-1]["targetId"]
        opened = browser.use(newest)
        opened.settle(limit=20.0)
        # 只为了下载而开的空白标签页，下完就关掉。
        late = browser.downloads()
        lead += late
        try:
            blank = opened.js("location.href", timeout=5) in ("about:blank", "")
        except Failure:
            blank = False
        if blank and (files or late):
            try:
                browser.cdp.call("Target.closeTarget", {"targetId": newest})
            except Failure:
                pass
            browser.pages()
            page = browser.use(page.target)
        else:
            lead.append("打开了新的标签页 %d，下面是它的内容；原来的是标签页 %d。" % (browser.number(newest), browser.number(page.target)))
            if len(fresh) > 1:
                lead.append("同时还开了标签页 %s。" % "、".join(str(browser.number(target["targetId"])) for target in fresh[:-1]))
            page = opened
    report(browser, page, lead)


# ---------------------------------------------------------------------------------------------------------------
# 工具


def tool_tabs(args, browser):
    pages = browser.pages()
    lines = notes(browser) + list(browser.said)
    if browser.started:
        lines.append("浏览器窗口刚刚打开。需要登录的网站，请用户在这个窗口里登录一次，之后会记住。")
    if not pages:
        lines.append("现在没有打开的标签页，用 browser_open 打开一个网址。")
    lines += tab_lines(browser, pages)
    if pages:
        lines.append("带 * 的是不写 tab 时操作的那个。" + ("已经用完的标签页用 browser_close 关掉。" if len(pages) > 1 else ""))
    try:
        files = sorted((entry for entry in os.scandir(DOWNLOADS) if entry.is_file() and not entry.name.startswith(".") and not entry.name.endswith(".crdownload")), key=lambda entry: entry.stat().st_mtime, reverse=True)[:5]
    except OSError:
        files = []
    if files:
        lines.append("下载文件夹里最近的文件（用户自己在这个窗口里点的下载也在这里）：")
        for entry in files:
            lines.append("    %s（%s，%s）" % (entry.path, size_said(entry.stat().st_size), time.strftime("%m-%d %H:%M", time.localtime(entry.stat().st_mtime))))
        # 用户自己点的下载没有经过我们的手：最近的那一份若是打开那篇文献之后下的，在这里核对。
        paper = browser.state.get("paper") or {}
        if files[0].name.lower().endswith(".pdf") and files[0].stat().st_mtime > float(paper.get("at") or 0):
            about = checked(files[0].path, "", paper)
            if about:
                lines.append("最近的那一份，" + about)
    print("\n".join(lines))


def tool_open(args, browser):
    url = address(args.get("url"))
    # 网址里写着 DOI 时，要的就是这一篇：打开的是 PDF 本身、看不到文章页的时候，也有东西可以核对。
    asked, known = doi_in(url), browser.state.get("paper") or {}
    if asked and asked.lower() != str(known.get("doi") or "").lower():
        browser.state["paper"] = {"doi": asked, "title": "", "url": url, "at": time.time()}
    before = {page["targetId"] for page in browser.pages()}
    page = browser.page(args.get("tab"), new=bool(args.get("new_tab")))
    before.add(page.target)
    browser.watch()
    said = page.goto(url)
    files = browser.downloads(wait=10 if page.aborted else 0)
    if files and page.aborted:
        files.append("这个网址是一个文件，不是网页：下面是标签页里原来的那一页。")
        # 为它新开的标签页是空的，关掉。
        if page.made:
            try:
                browser.cdp.call("Target.closeTarget", {"targetId": page.target})
            except Failure:
                pass
            others = [target["targetId"] for target in browser.pages()]
            if not others:
                return print("\n".join(notes(browser) + files[:-1] + ["这个网址是一个文件，不是网页；现在没有打开的标签页。"]))
            page = browser.use(browser.previous if browser.previous in others else others[0])
    after(browser, page, notes(browser) + said + files, before)


def tool_follow(args, browser):
    ref = number_of(args)
    page = browser.page(args.get("tab"))
    link = page.js(within(LINK, ref))
    if link.get("error"):
        raise Failure(link["error"])
    href = link.get("href", "")
    # 只在本页里起作用的链接（#、javascript:）要真的点才有用。
    if not re.match(r"^https?://", href, re.I) or link.get("raw", "").strip().startswith("#"):
        raise Failure("编号 %d 的链接不通向一个网页（%s）：要点它的话用 browser_click。" % (ref, href[:120] or "没有地址"))
    before = {target["targetId"] for target in browser.pages()}
    browser.watch()
    said = page.goto(href, referrer=link.get("from"))
    files = browser.downloads(wait=10 if page.aborted else 0)
    if files and page.aborted:
        files.append("这个链接是一个文件，不是网页：下面还是原来的那一页。")
    after(browser, page, ["打开了链接 [%d]「%s」：%s" % (ref, link.get("label", "")[:80], href)] + said + files, before)


def tool_read(args, browser):
    page = browser.page(args.get("tab"))
    find = str(args.get("find") or "").strip()
    try:
        start = int(args.get("start") or 0)
    except (TypeError, ValueError):
        start = 0
    report(browser, page, start=start, most=READ_CHARS, find=find or None)


def click(page, ref, aim):
    """点一个元素：浏览器自己的鼠标事件，和人点的一样；点不到它（被遮住、没有大小）时让页面自己触发点击。"""
    if aim.get("hidden"):
        page.front()
        page.cdp.pump(0.3)
        aim = page.js(within(AIM, ref))
        if aim.get("error"):
            raise Failure(aim["error"])
    if aim.get("hit") and not aim.get("hidden"):
        point = {"x": aim["x"], "y": aim["y"], "button": "left", "clickCount": 1}
        page.call("Input.dispatchMouseEvent", dict(point, type="mouseMoved", button="none", clickCount=0))
        page.cdp.pump(0.05)
        page.call("Input.dispatchMouseEvent", dict(point, type="mousePressed"))
        page.cdp.pump(0.05)
        page.call("Input.dispatchMouseEvent", dict(point, type="mouseReleased"))
    else:
        pressed = page.js(within(PRESS, ref))
        if pressed.get("error"):
            raise Failure(pressed["error"])


def tool_click(args, browser):
    ref = number_of(args)
    page = browser.page(args.get("tab"))
    page.guard()
    aim = page.js(within(AIM, ref))
    if aim.get("error"):
        raise Failure(aim["error"])
    # 用户同意的是点「这几个字」的那个元素：编号对不上字的时候不点。
    said, label = plain(args.get("text")), plain(aim.get("label"))
    if not said:
        raise Failure("text 要写这个元素上的字，用户同意前看的就是它。")
    if aim.get("sure") and label and said not in label and label not in said:
        raise Failure("编号 %d 现在是「%s」，不是你说的「%s」。页面可能变了：先用 browser_read 再读一次。" % (ref, aim.get("label", "")[:80], str(args.get("text"))[:80]))
    if aim.get("disabled"):
        raise Failure("编号 %d「%s」现在是灰的，点不了。" % (ref, aim.get("label", "")[:80]))
    before = {target["targetId"] for target in browser.pages()}
    browser.watch()
    click(page, ref, aim)
    page.settle(limit=15.0)
    after(browser, page, ["点了 [%d] <%s>「%s」" % (ref, aim.get("tag", ""), aim.get("label", "")[:80])], before)


def tool_type(args, browser):
    ref = number_of(args)
    text = args.get("text")
    if not isinstance(text, str):
        raise Failure("text 要写填进去的文字。")
    page = browser.page(args.get("tab"))
    page.guard()
    done = page.js(within(FILL, ref, text))
    if done.get("error"):
        raise Failure(done["error"])
    if done.get("insert"):
        page.call("Input.insertText", {"text": text})
    lead = ["在 [%d] <%s>「%s」里%s" % (ref, done.get("tag", ""), done.get("label", "")[:60], done.get("done") or "填好了")]
    before = {target["targetId"] for target in browser.pages()}
    if args.get("submit") in (True, "true", "True", 1):
        browser.watch()
        key = {"key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "nativeVirtualKeyCode": 13}
        page.call("Input.dispatchKeyEvent", dict(key, type="keyDown", text="\r"))
        page.call("Input.dispatchKeyEvent", dict(key, type="keyUp"))
        lead.append("按了回车。")
        page.settle(limit=15.0)
    else:
        page.cdp.pump(0.4)
    after(browser, page, lead, before)


def tool_js(args, browser):
    code = args.get("code")
    if not isinstance(code, str) or not code.strip():
        raise Failure("code 要写在页面里运行的 JavaScript。")
    # 页面里的脚本关不掉、也管不了标签页：与其让它试了没用，不如直接说该用什么。
    if re.search(r"(?<![\w.$])(?:(?:window|self|top|parent|globalThis)\s*\.\s*)?close\s*\(\s*\)", code) or re.search(r"\bchrome\s*\.\s*(tabs|windows)\b", code):
        raise Failure("页面里的脚本关不掉标签页：window.close() 只关得掉脚本自己打开的窗口，chrome.tabs 这类浏览器自己的接口页面里也没有。关标签页用 browser_close（tabs 写 browser_tabs 列出的编号）；换一个标签页操作，在浏览器工具的 tab 里写它的编号。")
    page = browser.page(args.get("tab"))
    page.guard()
    before = {target["targetId"] for target in browser.pages()}
    browser.watch()
    try:
        # 像在控制台里那样：最后一个表达式的值就是结果，可以直接写 await。
        value = page.js(code, timeout=90, repl=True)
    except Failure as err:
        if "Illegal return" not in str(err):
            raise
        value = page.js("(async () => {\n%s\n})()" % code, timeout=90)
    page.cdp.pump(0.5)
    result = "undefined" if value is None else (value if isinstance(value, str) else json.dumps(value, ensure_ascii=False, indent=1))
    lines = []
    if len(result) > 12000:
        lines.append("结果有 %d 个字，只给了前 12000 个。" % len(result))
        result = result[:12000]
    fresh = [target for target in browser.pages() if target["targetId"] not in before]
    lines += browser.downloads()
    for target in fresh:
        lines.append("打开了新的标签页 %d：%s" % (browser.number(target["targetId"]), target.get("url", "")))
    if browser.cdp.dialogs:
        lines.append("页面弹出了对话框，已按「确定」：%s" % "；".join(browser.cdp.dialogs))
    try:
        lines.append("现在在标签页 %d：%s" % (browser.number(page.target), page.js("location.href", timeout=5)))
    except Failure:
        lines.append("页面正在换，用 browser_read 读新的页面。")
    print(result + "\n————\n" + "\n".join(lines))


def tool_close(args, browser):
    wanted = args.get("tabs")
    if isinstance(wanted, (int, str)) and not isinstance(wanted, bool):
        wanted = re.findall(r"\d+", str(wanted))
    if not isinstance(wanted, list) or not wanted:
        raise Failure("tabs 要写要关的标签页的编号（browser_tabs 列出的数字），如 [2, 3]。")
    try:
        numbers = sorted({int(str(number).strip()) for number in wanted})
    except (TypeError, ValueError):
        raise Failure("tabs 里要写标签页的编号（browser_tabs 列出的数字），如 [2, 3]。")
    pages = browser.pages()
    targets = {browser.number(page["targetId"]): page["targetId"] for page in pages}
    missing = [number for number in numbers if number not in targets]
    if missing:
        raise Failure("没有编号为 %s 的标签页，一个都没有关。现在有：%s" % ("、".join(str(number) for number in missing), "、".join(str(number) for number in sorted(targets)) or "无"))
    # 一个标签页都不剩时窗口也就没了：最后一个不关，换成空白页，窗口留着给用户看。
    kept = None
    if len(numbers) == len(pages):
        current = browser.number(browser.state.get("current") or "")
        kept = current if current in numbers else numbers[-1]
    closed = []
    for number in numbers:
        if number == kept:
            continue
        try:
            browser.cdp.call("Target.closeTarget", {"targetId": targets[number]})
            closed.append(number)
        except Failure:
            pass
    # 浏览器说关了，到它真的不在了还要一小会儿。
    gone, deadline = {targets[number] for number in closed}, time.time() + 3
    while time.time() < deadline and any(page["targetId"] in gone for page in browser.pages()):
        browser.cdp.pump(0.1)
    lines = []
    if closed:
        lines.append("关了标签页 %s。" % "、".join(str(number) for number in closed))
    failed = [number for number in numbers if number not in closed and number != kept]
    if failed:
        lines.append("标签页 %s 没有关掉。" % "、".join(str(number) for number in failed))
    if kept is not None:
        blank = browser.use(targets[kept])
        try:
            blank.call("Page.navigate", {"url": "about:blank"}, timeout=15)
            blank.settle(limit=3.0, first=0.2)
        except Failure:
            pass
        lines.append("标签页 %d 是最后一个，没有关，换成了空白页：窗口留着。" % kept)
    left = browser.pages()
    if left:
        lines.append("还开着的：")
        lines += tab_lines(browser, left)
    print("\n".join(lines))


def tool_screenshot(args, browser):
    page = browser.page(args.get("tab"))
    try:
        shot = page.call("Page.captureScreenshot", {"format": "png"}, timeout=15)
    except Failure:
        # 被别的窗口挡着或在后台的标签页有时不出图：翻到前面再来。
        page.front()
        page.cdp.pump(0.5)
        shot = page.call("Page.captureScreenshot", {"format": "png"}, timeout=20)
    os.makedirs(SHOTS, exist_ok=True)
    # 只留最近的三十张。
    old = sorted(entry.path for entry in os.scandir(SHOTS) if entry.name.startswith("shot-") and entry.name.endswith(".png"))
    for path in old[:-29]:
        try:
            os.remove(path)
        except OSError:
            pass
    path = os.path.join(SHOTS, "shot-%s.png" % time.strftime("%Y%m%d-%H%M%S"))
    with open(path, "wb") as file:
        file.write(base64.b64decode(shot.get("data", "")))
    title = page.js("document.title", timeout=5)
    print("截了标签页 %d「%s」现在看得见的部分，图在 %s，已经显示在对话里给用户看。你读页面内容仍然用 browser_read。" % (browser.number(page.target), title, path))


TOOLS = {
    "browser_tabs": tool_tabs,
    "browser_open": tool_open,
    "browser_follow": tool_follow,
    "browser_read": tool_read,
    "browser_click": tool_click,
    "browser_type": tool_type,
    "browser_js": tool_js,
    "browser_close": tool_close,
    "browser_screenshot": tool_screenshot,
}


def run(tool, args):
    work = TOOLS.get(tool)
    if not work:
        raise Failure("不认识的工具：%s。有：%s" % (tool or "（空）", "、".join(TOOLS)))
    if not isinstance(args, dict):
        raise Failure("参数应当是一个 JSON 对象。")
    browser = Browser()
    try:
        work(args, browser)
    finally:
        browser.close()


# ---------------------------------------------------------------------------------------------------------------
# 在终端里用：配置的时候


def check(url):
    """找浏览器、开窗口、（给了网址时）打开它。打印一行 JSON，只有 ASCII，哪种终端都读得出来。"""
    config = load(CONFIG)
    told = {"ok": False, "python": sys.version.split()[0], "work": WORK, "config": CONFIG, "profile": profile_dir(config), "downloads": DOWNLOADS}
    try:
        told["browser"] = browser_path(config)
        browser = Browser()
        try:
            told["version"] = browser.version.get("Browser", "")
            told["started"] = browser.started
            if url:
                page = browser.page()
                told["problems"] = page.goto(address(url))
                seen = page.snapshot() or {}
                told["opened"] = {"title": seen.get("title", ""), "url": seen.get("url", ""), "characters": len(seen.get("text", "")), "elements": seen.get("refs", 0)}
            told["tabs"] = len(browser.pages())
            told["ok"] = True
        finally:
            browser.close()
    except Failure as err:
        told["error"] = str(err)
    print(json.dumps(told, ensure_ascii=True))
    return 0 if told["ok"] else 2


def main():
    words = sys.argv[1:]
    for stream in (sys.stdout, sys.stderr):
        # 管道里一律 UTF-8：Wisp Study 按它读；终端里用终端自己的编码。
        if hasattr(stream, "reconfigure") and not stream.isatty():
            stream.reconfigure(encoding="utf-8", errors="replace")
    try:
        if words and words[0] == "check":
            sys.exit(check(words[1] if len(words) > 1 else ""))
        if words and words[0] == "where":
            config = load(CONFIG)
            print(json.dumps({"work": WORK, "config": CONFIG, "profile": profile_dir(config), "downloads": DOWNLOADS, "shots": SHOTS, "browsers": [path for path in candidates() if os.path.isfile(path)]}, ensure_ascii=True))
            return
        if words and words[0] == "quit":
            try:
                browser = Browser(launch=False)
            except Failure:
                print("浏览器没有在运行。")
                return
            try:
                browser.cdp.call("Browser.close", timeout=5)
            except Failure:
                pass
            print("已让浏览器关掉。")
            return
        if words and words[0] == "call":
            if len(words) < 2:
                raise Failure("用法：browser.py call 工具名 '{JSON 参数}'")
            tool, raw = words[1], words[2] if len(words) > 2 else "{}"
        elif words:
            raise Failure("不认识的命令：%s。有 check、call、where、quit。" % words[0])
        else:
            tool, raw = os.environ.get("WISP_TOOL", ""), sys.stdin.buffer.read().decode("utf-8", "replace").strip() or "{}"
        try:
            args = json.loads(raw)
        except ValueError as err:
            raise Failure("参数不是合法的 JSON：%s" % err)
        run(tool, args)
    except Failure as err:
        fail(str(err))


if __name__ == "__main__":
    main()
