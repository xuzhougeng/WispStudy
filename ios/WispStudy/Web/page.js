// Run in a web page the person opened in the app (收这一页, docs/dev/mobile.md, "A page kept as it is shown"): what is on
// show, as a small HTML document for the computer to read. Both apps run this file as it is, after the page has loaded.
// A dialog open over the page is what is being read, and is taken alone.
// Gives a JSON text: {wait: true} while the page has no size yet, or while pictures further down, which a page loads only
// when they are scrolled to, are on their way (run it again in half a second; it gives up waiting by itself); then
// {title, site, date, url, html, text, links, over, check}; `over`: a dialog was taken; `text` and `links` are for a
// computer that cannot take a page yet.
(() => {
  const PICTURES_MOST = 8 << 20, WORDS_MOST = 60000, DIALOG_WORDS = 200, ASKED_MOST = 60, WAITS_MOST = 8;
  const LEFT_OUT = new Set(['SCRIPT', 'STYLE', 'LINK', 'META', 'TEMPLATE', 'NOSCRIPT', 'OBJECT', 'EMBED', 'VIDEO', 'AUDIO', 'INPUT', 'TEXTAREA', 'SELECT', 'BUTTON']);
  const KEPT = ['alt', 'id', 'class', 'role', 'title', 'lang', 'datetime', 'colspan', 'rowspan', 'start', 'value', 'reversed', 'encoding', 'display', 'aria-label', 'aria-hidden'];
  const line = words => (words || '').replace(/\s+/g, ' ').trim();
  const words = element => (element && (element.innerText || '')).trim();
  const meta = (...names) => {
    for (const name of names) for (const one of document.querySelectorAll('meta')) {
      if ((one.getAttribute('property') || one.getAttribute('name') || '').toLowerCase() === name && one.content) return line(one.content);
    }
    return '';
  };
  const shown = element => {
    if (!element.getClientRects().length) return false;
    const box = element.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && getComputedStyle(element).visibility !== 'hidden';
  };

  const waits = window.__wispStudyWaits || 0;
  const wait = () => { window.__wispStudyWaits = waits + 1; return JSON.stringify({ wait: true }); };
  // Not laid out yet: nothing stands at the middle of a screen of no size, and an open dialog would be passed by.
  if (waits < WAITS_MOST && !(innerWidth > 0 && innerHeight > 0)) return wait();

  // The dialog over the page: what stands at the middle of the screen and says it is a dialog, or stands still over most
  // of it. One that holds the page's own main part is the page.
  const dialog = () => {
    const main = document.querySelector('main, #js_content');
    const reads = element => shown(element) && !(main && element.contains(main)) && words(element).length >= DIALOG_WORDS;
    const said = element => element.matches('dialog[open], [role="dialog"], [role="alertdialog"], [aria-modal="true"]');
    const over = element => {
      if (getComputedStyle(element).position !== 'fixed') return false;
      const box = element.getBoundingClientRect();
      return box.width * box.height >= innerWidth * innerHeight * 0.4;
    };
    let still = null;
    for (let at = document.elementFromPoint(innerWidth / 2, innerHeight / 2); at && at !== document.body && at !== document.documentElement; at = at.parentElement) {
      if (said(at) && reads(at)) return at;
      if (over(at) && reads(at)) still = at;
    }
    return still;
  };

  const page = document.implementation.createHTMLDocument('');
  let left = PICTURES_MOST;
  // A picture as its own bytes, when the page may read it (its own site's, already loaded); else nothing.
  const drawn = (picture, width, height) => {
    if (!width || !height || left <= 0) return '';
    try {
      const scale = Math.min(1, 1600 / Math.max(width, height));
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.round(width * scale));
      canvas.height = Math.max(1, Math.round(height * scale));
      const context = canvas.getContext('2d');
      context.fillStyle = '#fff';
      context.fillRect(0, 0, canvas.width, canvas.height);
      context.drawImage(picture, 0, 0, canvas.width, canvas.height);
      const data = canvas.toDataURL('image/jpeg', 0.85);
      if (!data.startsWith('data:image/jpeg') || data.length > left) return '';
      left -= data.length;
      return data;
    } catch (_) { return ''; }
  };
  const image = (src, alt) => {
    const out = page.createElement('img');
    out.setAttribute('src', src);
    if (alt) out.setAttribute('alt', alt);
    return out;
  };
  const copy = (node, into) => {
    if (node.nodeType === 3) { into.appendChild(page.createTextNode(node.data)); return; }
    if (node.nodeType !== 1 || LEFT_OUT.has(node.tagName)) return;
    const style = getComputedStyle(node);
    if (style.display === 'none') return;
    if (node.tagName === 'IMG') {
      if (!shown(node) || (node.naturalWidth && node.naturalWidth < 24)) return;
      const src = node.currentSrc || node.src || '';
      const own = (node.complete && drawn(node, node.naturalWidth, node.naturalHeight)) || (/^https?:/.test(src) ? src : '');
      if (own) into.appendChild(image(own, node.alt));
      return;
    }
    if (node.tagName === 'CANVAS') {
      const own = node.width >= 100 && shown(node) && drawn(node, node.width, node.height);
      if (own) into.appendChild(image(own, node.getAttribute('aria-label')));
      return;
    }
    if (node.tagName === 'IFRAME') {
      let inner = null;
      try { inner = node.contentDocument && node.contentDocument.body; } catch (_) { }
      if (inner && shown(node)) { const out = page.createElement('div'); into.appendChild(out); inner.childNodes.forEach(child => copy(child, out)); }
      return;
    }
    if (node.namespaceURI === 'http://www.w3.org/2000/svg') return;
    const out = page.importNode(node, false);
    for (const name of out.getAttributeNames()) if (!KEPT.includes(name)) out.removeAttribute(name);
    if (node.tagName === 'A' && node.getAttribute('href')) {
      const href = node.getAttribute('href');
      if (href.startsWith('#') || /^(https?|mailto):/.test(node.href)) out.setAttribute('href', href.startsWith('#') ? href : node.href);
    }
    into.appendChild(out);
    const slotted = node.tagName === 'SLOT' ? node.assignedNodes() : [];
    (node.shadowRoot || (slotted.length ? { childNodes: slotted } : node)).childNodes.forEach(child => {
      if (style.visibility === 'hidden' && child.nodeType === 3) return;
      copy(child, out);
    });
  };

  const body = document.body;
  const open = body ? dialog() : null;
  const root = open || body;
  if (!root) return JSON.stringify({ title: '', site: '', date: '', url: location.href, html: '', text: '', links: [], over: false, check: false });
  const pictures = [...root.querySelectorAll('img')].filter(shown).slice(0, ASKED_MOST);
  for (const picture of pictures) if (picture.loading === 'lazy') picture.loading = 'eager';
  if (waits < WAITS_MOST && pictures.some(picture => !picture.complete)) return wait();
  window.__wispStudyWaits = 0;
  let title = meta('og:title', 'twitter:title') || line(document.title);
  if (open) {
    const named = (open.getAttribute('aria-labelledby') || '').split(/\s+/).map(id => id && document.getElementById(id)).filter(Boolean);
    const heads = [...named, ...open.querySelectorAll('h1, h2, h3, h4')].filter(shown).map(words).map(line).filter(Boolean);
    title = heads[0] || line(open.getAttribute('aria-label')) || title;
  }
  const site = meta('og:site_name', 'application-name') || location.hostname.replace(/^www\./, '');
  const date = (meta('article:published_time', 'og:published_time', 'date', 'pubdate').match(/^\d{4}(-\d{2}){0,2}/) || [''])[0];

  const add = (name, value) => { if (!value) return; const one = page.createElement('meta'); one.setAttribute('property', name); one.setAttribute('content', value); page.head.appendChild(one); };
  const charset = page.createElement('meta');
  charset.setAttribute('charset', 'utf-8');
  page.head.prepend(charset);
  page.title = title;
  add('og:title', title);
  add('og:site_name', site);
  add('article:published_time', date);
  add('og:url', location.href);
  if (document.documentElement.lang) page.documentElement.lang = document.documentElement.lang;
  if (open) {
    // Itself, not a dialog over anything: the page it stood over is not sent.
    const out = page.createElement('main');
    page.body.appendChild(out);
    (open.shadowRoot || open).childNodes.forEach(child => copy(child, out));
  } else {
    body.childNodes.forEach(child => copy(child, page.body));
  }
  const text = words(root).slice(0, WORDS_MOST);
  const links = [...new Set([...root.querySelectorAll('a[href]')].map(a => a.href).filter(href => /^https?:/.test(href)))].slice(0, 500);
  return JSON.stringify({ title, site, date, url: location.href, html: '<!DOCTYPE html>\n' + page.documentElement.outerHTML, text, links, over: !!open, check: /环境异常|完成验证后即可继续访问/.test((body.innerText || '').slice(0, 2000)) });
})()
