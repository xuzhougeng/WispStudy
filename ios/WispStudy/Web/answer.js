// Draws an answer of the assistant: Markdown (markdown-it, no raw HTML) with formulas (KaTeX).
// The app calls `wispRender(markdown, note)`; links are handed to the app and opened nowhere here.
(function () {
  'use strict';

  // $…$, \(…\) inline; $$…$$, \[…\] as blocks. A `$` followed by a digit and a space-less
  // run is still read as money when it does not close on the same line.
  function mathInline(state, silent) {
    const src = state.src, start = state.pos;
    let open, close;
    if (src.startsWith('\\(', start)) { open = '\\('; close = '\\)'; }
    else if (src[start] === '$' && src[start + 1] !== '$') { open = '$'; close = '$'; }
    else return false;
    const from = start + open.length;
    if (open === '$' && (src[from] === ' ' || src[from] === undefined)) return false;
    let end = src.indexOf(close, from);
    while (end > 0 && src[end - 1] === '\\') end = src.indexOf(close, end + 1);
    if (end < 0 || end === from) return false;
    const body = src.slice(from, end);
    if (open === '$' && (/\n\s*\n/.test(body) || body.endsWith(' '))) return false;
    if (!silent) { const t = state.push('math_inline', 'math', 0); t.content = body; }
    state.pos = end + close.length;
    return true;
  }

  function mathBlock(state, startLine, endLine, silent) {
    let pos = state.bMarks[startLine] + state.tShift[startLine];
    const max = state.eMarks[startLine];
    const line = state.src.slice(pos, max);
    let close;
    if (line.startsWith('$$')) close = '$$';
    else if (line.startsWith('\\[')) close = '\\]';
    else return false;
    if (silent) return true;
    let body = line.slice(2), next = startLine, found = false;
    if (body.trim().endsWith(close)) { body = body.trim().slice(0, -close.length); found = true; }
    while (!found) {
      next++;
      if (next >= endLine) break;
      const text = state.src.slice(state.bMarks[next] + state.tShift[next], state.eMarks[next]);
      if (text.trim().endsWith(close)) { body += '\n' + text.trim().slice(0, -close.length); found = true; }
      else body += '\n' + text;
    }
    state.line = next + 1;
    const t = state.push('math_block', 'math', 0);
    t.block = true; t.content = body; t.map = [startLine, state.line];
    return true;
  }

  function tex(content, display) {
    try { return katex.renderToString(content, { displayMode: display, throwOnError: false, output: 'htmlAndMathml', strict: 'ignore' }); }
    catch (e) { const s = document.createElement('span'); s.className = 'math-error'; s.textContent = content; return s.outerHTML; }
  }

  const md = window.markdownit({ html: false, linkify: false, breaks: false, typographer: false });
  md.inline.ruler.after('escape', 'math_inline', mathInline);
  md.block.ruler.after('blockquote', 'math_block', mathBlock, { alt: ['paragraph', 'reference', 'blockquote', 'list'] });
  md.renderer.rules.math_inline = (tokens, i) => tex(tokens[i].content, false);
  md.renderer.rules.math_block = (tokens, i) => tex(tokens[i].content, true) + '\n';
  md.renderer.rules.table_open = () => '<div class="table"><table>\n';
  md.renderer.rules.table_close = () => '</table></div>\n';
  // A diagram (```mermaid) is drawn by mermaid.js from the app's own files, loaded the first time an answer has
  // one: 5 MB that an answer without a diagram never reads. What it drew is kept by theme and source, so an
  // answer drawn again as it streams puts the same picture back at once. One still being written shows its
  // source as it comes; one mermaid could not read shows its source under a line saying so.
  const fence = md.renderer.rules.fence;
  const drawn = new Map();       // theme + '\n' + source → the SVG, or null when it could not be drawn
  const keys = [];               // a waiting diagram names its key by its place here
  const drawing = new Set();
  let mermaidLoad = null, mermaidTheme = '', count = 0, lastNote = '';

  function isDiagram(token) { return token.info.trim().toLowerCase() === 'mermaid'; }
  function keyOf(source) { return theme() + '\n' + source; }
  function theme() {
    const html = document.documentElement.classList;
    if (html.contains('wisp-dark')) return 'dark';
    if (html.contains('wisp-light')) return 'light';
    return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
  }

  md.renderer.rules.fence = (tokens, i, options, env, self) => {
    const html = fence(tokens, i, options, env, self);
    if (!isDiagram(tokens[i]) || env.open === i) return html;
    const key = keyOf(tokens[i].content);
    const svg = drawn.get(key);
    if (svg) return '<div class="diagram">' + svg + '</div>\n';
    if (svg === null) return failed(html);
    let n = keys.indexOf(key);
    if (n < 0) { n = keys.length; keys.push(key); }
    return html.replace('<pre>', '<pre class="diagram-waiting" data-diagram="' + n + '">');
  };

  function failed(html) {
    return html.replace('<pre>', '<pre class="mermaid-source" data-note="' + md.utils.escapeHtml(lastNote) + '">');
  }

  // The last fence of a text still coming, when its closing line has not come yet.
  function openFence(tokens, text) {
    const lines = text.split('\n');
    for (let i = tokens.length - 1; i >= 0; i--) {
      const t = tokens[i];
      if (t.type !== 'fence') continue;
      const last = t.map[1] - 1;
      const closed = last > t.map[0] && /^\s*(`{3,}|~{3,})\s*$/.test(lines[last] || '');
      return closed ? -1 : i;
    }
    return -1;
  }

  function withMermaid() {
    if (window.mermaid) return Promise.resolve();
    if (!mermaidLoad) {
      mermaidLoad = new Promise((done, fail) => {
        const script = document.createElement('script');
        script.src = 'vendor/mermaid/mermaid.min.js';
        script.onload = () => (window.mermaid ? done() : fail(new Error('mermaid')));
        script.onerror = fail;
        document.head.appendChild(script);
      });
      mermaidLoad.catch(() => { mermaidLoad = null; });
    }
    return mermaidLoad;
  }

  // The page's own colours and type, so a diagram looks like the answer around it and not like mermaid's sample.
  function mermaidConfig(dark) {
    const body = getComputedStyle(document.body);
    const size = Math.round((parseFloat(body.fontSize) || 16) * 0.85);
    const ink = dark ? '#ece8e1' : '#1f1d1a', muted = dark ? '#a39d94' : '#6b665f';
    const ground = getComputedStyle(document.documentElement).getPropertyValue('--ground').trim() || (dark ? '#000000' : '#ffffff');
    return {
      startOnLoad: false,
      securityLevel: 'strict',
      theme: 'base',
      darkMode: dark,
      fontFamily: body.fontFamily,
      flowchart: { useMaxWidth: false, htmlLabels: false },
      sequence: { useMaxWidth: false },
      themeVariables: {
        darkMode: dark,
        fontFamily: body.fontFamily,
        fontSize: size + 'px',
        background: ground,
        edgeLabelBackground: ground,
        primaryColor: dark ? '#2e2b27' : '#f3efe9',
        primaryBorderColor: muted,
        primaryTextColor: ink,
        secondaryColor: dark ? '#302a45' : '#ece8f8',
        secondaryBorderColor: muted,
        secondaryTextColor: ink,
        tertiaryColor: dark ? '#252320' : '#f8f6f2',
        tertiaryBorderColor: muted,
        tertiaryTextColor: ink,
        lineColor: muted,
        textColor: ink,
        noteBkgColor: dark ? '#3a3420' : '#fbf3d5',
        noteTextColor: ink,
        noteBorderColor: muted,
      },
    };
  }

  function drawWaiting() {
    const waiting = document.querySelectorAll('pre[data-diagram]');
    if (!waiting.length) return;
    withMermaid().then(() => {
      for (const pre of waiting) {
        const key = keys[Number(pre.dataset.diagram)];
        if (key !== undefined && !drawn.has(key) && !drawing.has(key)) draw(key);
      }
    }, () => {
      // The script itself would not load: every diagram waiting shows its source.
      for (const pre of waiting) { const key = keys[Number(pre.dataset.diagram)]; if (key !== undefined) { drawn.set(key, null); place(key); } }
    });
  }

  function draw(key) {
    drawing.add(key);
    const cut = key.indexOf('\n');
    const dark = key.slice(0, cut) === 'dark', source = key.slice(cut + 1);
    if (mermaidTheme !== key.slice(0, cut)) { mermaidTheme = key.slice(0, cut); window.mermaid.initialize(mermaidConfig(dark)); }
    const id = 'wisp-diagram-' + (++count);
    Promise.resolve()
      .then(() => window.mermaid.render(id, source))
      .then((out) => drawn.set(key, out.svg), () => drawn.set(key, null))
      .then(() => {
        // What mermaid leaves in the body while it measures, or after a failure.
        for (const left of [document.getElementById(id), document.getElementById('d' + id)]) if (left && !left.closest('#answer')) left.remove();
        drawing.delete(key);
        place(key);
      });
  }

  function place(key) {
    const n = keys.indexOf(key), svg = drawn.get(key);
    for (const pre of document.querySelectorAll('pre[data-diagram="' + n + '"]')) {
      const box = document.createElement('div');
      box.innerHTML = svg ? '<div class="diagram">' + svg + '</div>' : failed(pre.outerHTML.replace(/<pre[^>]*>/, '<pre>'));
      const made = box.firstElementChild;
      pre.replaceWith(made);
      if (svg) fit(made);
    }
    tellHeight();
  }

  // A diagram as wide as the answer or a little wider is shrunk to fit; a much wider one keeps its size and
  // scrolls sideways, as a table does, so its words stay readable.
  function fit(box) {
    const svg = box.querySelector('svg');
    if (!svg) return;
    const width = (svg.viewBox && svg.viewBox.baseVal && svg.viewBox.baseVal.width) || parseFloat(svg.getAttribute('width')) || 0;
    const room = box.clientWidth;
    svg.removeAttribute('height');
    svg.style.height = 'auto';
    if (width && room && width > room * 1.6) { svg.style.width = width + 'px'; svg.style.maxWidth = 'none'; }
    else { svg.style.width = '100%'; svg.style.maxWidth = width ? width + 'px' : '100%'; }
  }
  const linkOpen = md.renderer.rules.link_open || ((tokens, i, options, env, self) => self.renderToken(tokens, i, options));
  md.renderer.rules.link_open = (tokens, i, options, env, self) => {
    const href = tokens[i].attrGet('href') || '';
    if (href.startsWith('wisp-study://')) tokens[i].attrJoin('class', 'cite');
    return linkOpen(tokens, i, options, env, self);
  };

  let lastHeight = 0;
  function tellHeight() {
    const h = Math.ceil(document.getElementById('answer').getBoundingClientRect().height);
    if (h !== lastHeight) { lastHeight = h; post('height', h); }
  }
  function post(name, value) {
    const handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers[name];
    if (handler) handler.postMessage(value);
  }

  // While an answer streams, the end of it may be half a formula or half a link: that tail is held
  // back until it closes, so it is not drawn as raw `$` or brackets for a moment.
  function settled(text) {
    const blocks = text.split('$$');
    if (blocks.length % 2 === 0) return text.slice(0, text.lastIndexOf('$$'));
    const para = text.lastIndexOf('\n\n') + 1;
    const tail = text.slice(para);
    const dollars = (tail.replace(/\\\$|\$\$/g, '').match(/\$/g) || []).length;
    if (dollars % 2 === 1) return text.slice(0, para + tail.lastIndexOf('$'));
    const link = /\[[^\[\]\n]*(\]\([^)\s]*)?$/.exec(tail);
    if (link) return text.slice(0, para + link.index);
    return text;
  }

  // `mermaidNote` is the line over a diagram that could not be drawn, in the app's language.
  let last = null;
  window.wispRender = function (markdown, mermaidNote, coming) {
    last = [markdown, mermaidNote, coming];
    lastNote = mermaidNote || '';
    const text = coming ? settled(markdown || '') : (markdown || '');
    const env = {};
    const tokens = md.parse(text, env);
    env.open = coming ? openFence(tokens, text) : -1;
    const answer = document.getElementById('answer');
    answer.innerHTML = md.renderer.render(tokens, md.options, env);
    for (const box of answer.querySelectorAll('.diagram')) fit(box);
    tellHeight();
    drawWaiting();
  };

  // The system turned light or dark (the iPhone; on Android the app sets a class and draws again itself).
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
    if (last && !document.documentElement.className) window.wispRender(last[0], last[1], last[2]);
  });

  document.addEventListener('click', (e) => {
    const a = e.target.closest('a');
    if (!a) return;
    e.preventDefault();
    post('link', a.getAttribute('href') || '');
  }, true);

  document.addEventListener('DOMContentLoaded', () => {
    new ResizeObserver(tellHeight).observe(document.getElementById('answer'));
    post('ready', true);
  });
})();
