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
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
import urllib.request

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
        names = [("Google Chrome", "Google Chrome"), ("Microsoft Edge", "Microsoft Edge"), ("Chromium", "Chromium"), ("Brave Browser", "Brave Browser")]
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
    extra = [str(arg) for arg in config.get("args") or [] if str(arg).startswith("--")]
    # 这几项是插件自己要定的，配置里再写也不算。
    extra = [arg for arg in extra if not arg.startswith(("--remote-debugging", "--user-data-dir", "--headless"))]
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
  return {title: document.title, url: location.href, text: lines.join('\n'), refs: refs.length, ready: document.readyState, type: document.contentType, hidden: document.visibilityState !== 'visible'};
})()"""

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


STEADY = "[location.href, document.readyState, document.body ? document.body.innerText.length : 0].join(' ')"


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
        if self.state.get("current") not in numbers:
            self.state["current"] = None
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


def report(browser, page, lead=(), start=0, most=PAGE_CHARS, find=None):
    seen = page.snapshot() or {}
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
            page = opened
    report(browser, page, lead)


# ---------------------------------------------------------------------------------------------------------------
# 工具


def tool_tabs(args, browser):
    pages = browser.pages()
    lines = notes(browser)
    if browser.started:
        lines.append("浏览器窗口刚刚打开。需要登录的网站，请用户在这个窗口里登录一次，之后会记住。")
    if not pages:
        lines.append("现在没有打开的标签页，用 browser_open 打开一个网址。")
    for page in pages:
        mark = "*" if page["targetId"] == browser.state.get("current") else " "
        lines.append("%s 标签页 %d · %s\n    %s" % (mark, browser.number(page["targetId"]), page.get("title") or "（没有标题）", page.get("url", "")))
    if pages:
        lines.append("带 * 的是不写 tab 时操作的那个。")
    try:
        files = sorted((entry for entry in os.scandir(DOWNLOADS) if entry.is_file() and not entry.name.startswith(".") and not entry.name.endswith(".crdownload")), key=lambda entry: entry.stat().st_mtime, reverse=True)[:5]
    except OSError:
        files = []
    if files:
        lines.append("下载文件夹里最近的文件（用户自己在这个窗口里点的下载也在这里）：")
        for entry in files:
            lines.append("    %s（%s，%s）" % (entry.path, size_said(entry.stat().st_size), time.strftime("%m-%d %H:%M", time.localtime(entry.stat().st_mtime))))
    print("\n".join(lines))


def tool_open(args, browser):
    url = address(args.get("url"))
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
    page = browser.page(args.get("tab"))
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
