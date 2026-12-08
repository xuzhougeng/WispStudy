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
  const fence = md.renderer.rules.fence;
  md.renderer.rules.fence = (tokens, i, options, env, self) => {
    const html = fence(tokens, i, options, env, self);
    // A diagram is shown as its source for now (docs/dev/mobile.md).
    if (tokens[i].info.trim() === 'mermaid') return html.replace('<pre>', '<pre class="mermaid-source" data-note="' + (env.mermaidNote || '') + '">');
    return html;
  };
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

  window.wispRender = function (markdown, mermaidNote, coming) {
    const text = coming ? settled(markdown || '') : (markdown || '');
    document.getElementById('answer').innerHTML = md.render(text, { mermaidNote: mermaidNote || '' });
    tellHeight();
  };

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
