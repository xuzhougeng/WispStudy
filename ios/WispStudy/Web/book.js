// An EPUB as both phones read it: the pieces the computer read of it (`read_book`, docs/dev/mobile.md, "The EPUB
// reader") drawn one under another. The app serves this page, the book beside it (`book-data/text.json`) and its
// pictures (`book-data/picture/<path>`), and speaks to it through `wispBook`; the page tells the app what happens as
// JSON (`post`): `ready`, `open`, `place`, `cited`, `link`, `failed`. Pieces are counted from 0, pages from 1.
(function () {
  'use strict';
  let book = null;
  /** The element of each piece. */
  let blocks = [];
  /** The place read: the piece at the top of the view, and how far through it the top stands. */
  let at = { piece: 0, through: 0 };
  /** Until when a scroll is the page's own doing (a new width, a new size), not the reader's. */
  let holding = 0;
  let words = { back: '%d' };
  let from = null;

  const post = (message) => {
    const text = JSON.stringify(message);
    if (window.WispBook) window.WispBook.post(text);
    else window.webkit.messageHandlers.book.postMessage(text);
  };
  const make = (name, className) => {
    const element = document.createElement(name);
    if (className) element.className = className;
    return element;
  };

  // ---- Drawing

  const TAGS = { b: 'strong', i: 'em', s: 's', u: 'u', c: 'code', '^': 'sup', _: 'sub' };

  function write(runs, into) {
    for (const [text, marks = '', link = ''] of runs || []) {
      let node = document.createTextNode(text);
      for (const mark of marks) {
        if (!TAGS[mark]) continue;
        const around = make(TAGS[mark]);
        around.append(node);
        node = around;
      }
      if (link) {
        const a = make('a');
        a.href = link;
        a.append(node);
        node = a;
      }
      into.append(node);
    }
    return into;
  }

  function picture(piece) {
    const figure = make('figure');
    const img = make('img');
    img.alt = piece.alt || '';
    // Fetched as they come near: the book may hold hundreds.
    img.loading = 'lazy';
    img.decoding = 'async';
    if (piece.width && piece.height) { img.width = piece.width; img.height = piece.height; }
    // One whose size was not known moves what is under it: the line read stays where it was.
    img.addEventListener('load', () => { if (!piece.width) stay(); });
    img.addEventListener('error', () => {
      const gone = make('div', 'gone');
      gone.textContent = piece.alt || '—';
      img.replaceWith(gone);
      stay();
    });
    img.src = 'book-data/picture/' + piece.file.split('/').map(encodeURIComponent).join('/');
    figure.append(img);
    return figure;
  }

  function table(piece) {
    const around = make('div', 'table');
    const drawn = make('table');
    piece.rows.forEach((row, n) => {
      const line = make('tr');
      for (const cell of row) line.append(write(cell, make(n < piece.head ? 'th' : 'td')));
      drawn.append(line);
    });
    around.append(drawn);
    return around;
  }

  function math(piece) {
    const block = make('div', 'math');
    try {
      katex.render(piece.tex, block, { displayMode: true, throwOnError: true, strict: 'ignore', trust: false });
    } catch (_) {
      block.textContent = piece.said || piece.tex;
    }
    return block;
  }

  function draw(piece) {
    let block;
    switch (piece.kind) {
      case 'heading': block = write(piece.text, make('h' + Math.min(Math.max(piece.level, 1), 6))); break;
      case 'code': block = write(piece.text, make('pre')); break;
      case 'rule': block = make('hr'); break;
      case 'table': block = table(piece); break;
      case 'picture': block = picture(piece); break;
      case 'math': block = math(piece); break;
      case 'item':
        block = write(piece.text, make('div', 'p item'));
        if (piece.mark) block.dataset.mark = piece.mark;
        break;
      default: block = write(piece.text, make('div', 'p'));
    }
    if (piece.quote) block.classList.add('quote');
    if (piece.indent) block.style.setProperty('--in', Math.min(piece.indent, 5));
    return block;
  }

  // ---- Where it is read

  /** The page (from 1) a piece is on. */
  function pageOf(piece) {
    let low = 0, high = book.pages.length;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (book.pages[middle] <= piece) low = middle + 1; else high = middle;
    }
    return Math.max(low, 1);
  }

  /** The first piece that reaches under the top of the view. */
  function read() {
    let low = 0, high = blocks.length - 1;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (blocks[middle].getBoundingClientRect().bottom > 1) high = middle; else low = middle + 1;
    }
    const box = blocks[low].getBoundingClientRect();
    return { piece: low, through: box.height > 0 ? Math.min(Math.max(-box.top / box.height, 0), 1) : 0 };
  }

  function tell() {
    post({ kind: 'place', piece: at.piece, through: at.through, page: pageOf(at.piece), pages: book.pages.length });
  }

  function stand(place) {
    const piece = Math.min(Math.max(place.piece, 0), blocks.length - 1);
    at = { piece, through: place.through || 0 };
    holding = performance.now() + 300;
    const box = blocks[piece].getBoundingClientRect();
    // A piece begun with stands a little under the bar.
    const above = at.through > 0 ? 0 : 12;
    window.scrollTo(0, Math.max(window.scrollY + box.top + at.through * box.height - above, 0));
  }

  /** Where it was, after what stands above it changed its height. */
  function stay() {
    if (book) stand(at);
  }

  function go(place) {
    stand(place);
    tell();
  }

  let told = 0;
  function scrolled() {
    if (!book || told) return;
    told = setTimeout(() => {
      told = 0;
      if (performance.now() < holding) return;
      at = read();
      if (from && Math.abs(pageOf(at.piece) - from.landed) > 1) leaveBack();
      tell();
    }, 120);
  }

  // ---- A link in the book, and back

  const button = () => document.getElementById('back');

  function leaveBack() {
    from = null;
    button().hidden = true;
  }

  function jump(piece) {
    const was = from ? from.place : at;
    go({ piece, through: 0 });
    from = { place: was, landed: pageOf(piece) };
    button().textContent = words.back.replace('%d', pageOf(was.piece));
    button().hidden = false;
  }

  function clicked(event) {
    const link = event.target.closest('a');
    if (!link) return;
    event.preventDefault();
    const to = link.getAttribute('href');
    if (/^#\d+$/.test(to)) jump(Number(to.slice(1)));
    else post({ kind: 'link', to });
  }

  // ---- A sentence cited

  const LIGATURES = { 'ﬀ': 'ff', 'ﬁ': 'fi', 'ﬂ': 'fl', 'ﬃ': 'ffi', 'ﬄ': 'ffl' };
  const LETTER = /[\p{L}\p{N}]/u;
  const bareLetter = (c) => LIGATURES[c] || (LETTER.test(c) ? c.toLowerCase() : '');
  /** A text without its spaces and signs, as the computer compares one (`fulltext::bare`). */
  const bare = (text) => Array.from(text, bareLetter).join('');

  /** A piece's words as the computer keeps them in the book's text (`Piece::words`). */
  function said(piece) {
    const text = (runs) => (runs || []).map((run) => run[0]).join('');
    if (piece.kind === 'table') return piece.rows.flat().map(text).join(' ');
    if (piece.kind === 'math') return piece.said || '';
    return (piece.mark || '') + ' ' + text(piece.text);
  }

  /** Where a quotation begins, on the page or the nearest that has it: the piece, and the letter of it (`bare`). */
  function find(page, quote) {
    const whole = bare(quote);
    const pages = book.pages.map((_, n) => n).sort((a, b) => Math.abs(a - page + 1) - Math.abs(b - page + 1));
    const kept = new Map();
    const textOf = (n) => {
      if (!kept.has(n)) {
        const starts = [];
        let text = '';
        for (let i = book.pages[n]; i < (book.pages[n + 1] ?? blocks.length); i++) { starts.push([text.length, i]); text += bare(said(book.pieces[i])); }
        kept.set(n, { text, starts });
      }
      return kept.get(n);
    };
    for (const length of [whole.length, 40, 20]) {
      const wanted = whole.slice(0, length);
      if (wanted.length < 6) break;
      for (const n of pages) {
        const { text, starts } = textOf(n);
        const found = text.indexOf(wanted);
        if (found < 0) continue;
        const [start, piece] = starts.filter(([start]) => start <= found).pop();
        return { piece, letter: found - start, length: whole.length, exact: wanted.length === whole.length };
      }
    }
    return null;
  }

  /** The words of a quotation found, as a range of the page; null where the piece is no plain text. */
  function rangeOf(found) {
    const kind = book.pieces[found.piece].kind;
    if (kind === 'math' || kind === 'picture') return null;
    // What stands before an item's words is not in them.
    let skip = Math.max(found.letter - bare(book.pieces[found.piece].mark || '').length, 0), left = found.length;
    const range = document.createRange();
    let begun = false;
    // One not found whole is marked to the end of the paragraph it begins in, at most.
    for (let i = found.piece; i < blocks.length && left > 0 && (i === found.piece || found.exact); i++) {
      if (i > found.piece) left -= bare(book.pieces[i].mark || '').length;
      const walker = document.createTreeWalker(blocks[i], NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node && left > 0; node = walker.nextNode()) {
        let offset = 0;
        for (const c of node.data) {
          const size = bareLetter(c).length;
          if (size && skip > 0) skip -= size;
          else if (size) {
            if (!begun) { range.setStart(node, offset); begun = true; }
            left -= size;
            range.setEnd(node, offset + c.length);
            if (left <= 0) break;
          }
          offset += c.length;
        }
      }
    }
    return begun ? range : null;
  }

  /** To a page, and the sentence `quote` on it or near it, which is marked. */
  function cite(page, quote) {
    const start = book.pages[Math.min(Math.max(page, 1), book.pages.length) - 1];
    const found = quote ? find(page, quote) : null;
    if (quote) post({ kind: 'cited', found: !!found });
    if (!found) return go({ piece: start, through: 0 });
    const range = rangeOf(found);
    if (range && window.Highlight && CSS.highlights) CSS.highlights.set('cited', new Highlight(range));
    else blocks[found.piece].classList.add('cited');
    // A quarter of the way down, what leads to it in view.
    const top = (range || blocks[found.piece]).getBoundingClientRect().top;
    window.scrollTo(0, Math.max(window.scrollY + top - window.innerHeight / 4, 0));
    at = read();
    holding = performance.now() + 300;
    tell();
  }

  // ---- What the app asks

  window.wispBook = {
    /** Draws the book and goes to where it is to be read: `at` (a place), else `page` with `quote`, else its top. */
    async open(options) {
      words = options.words || words;
      this.look(options.look);
      this.size(options.size);
      try {
        book = await (await fetch('book-data/text.json')).json();
      } catch (error) {
        post({ kind: 'failed', why: String(error) });
        return;
      }
      const main = document.getElementById('book');
      const all = document.createDocumentFragment();
      blocks = [];
      book.pages.forEach((start, n) => {
        const section = make('section');
        section.dataset.page = n + 1;
        for (let i = start; i < (book.pages[n + 1] ?? book.pieces.length); i++) {
          const block = draw(book.pieces[i]);
          blocks.push(block);
          section.append(block);
        }
        all.append(section);
      });
      main.replaceChildren(all);
      if (options.at) go(options.at); else if (options.page) cite(options.page, options.quote || ''); else go({ piece: 0, through: 0 });
      post({ kind: 'open' });
    },
    /** The page's colour: `light`, `sepia` or `dark`. */
    look(name) { document.documentElement.className = name; },
    /** The size of the text, 1 the system's own. */
    size(times) {
      document.documentElement.style.setProperty('--size', times);
      stay();
    },
    /** To a heading of the contents. */
    go(piece) { leaveBack(); go({ piece, through: 0 }); },
    /** The words selected and the pages they begin and end on; null when nothing is. */
    selected() {
      const selection = window.getSelection();
      const text = selection.toString().trim();
      if (!text || !selection.rangeCount) return null;
      const range = selection.getRangeAt(0);
      const pageAt = (node) => Number((node.nodeType === 1 ? node : node.parentElement)?.closest('section')?.dataset.page) || 0;
      const page = pageAt(range.startContainer) || 1;
      return { text, page, last: Math.max(pageAt(range.endContainer), page) };
    },
    unselect() { window.getSelection().removeAllRanges(); },
  };

  document.addEventListener('DOMContentLoaded', () => {
    document.addEventListener('click', clicked);
    button().addEventListener('click', () => { const was = from; leaveBack(); if (was) go(was.place); });
    window.addEventListener('scroll', scrolled, { passive: true });
    // Another width (the phone turned, a column put away): the same line at the top.
    let width = window.innerWidth;
    window.addEventListener('resize', () => {
      if (window.innerWidth === width) return;
      width = window.innerWidth;
      stay();
    });
    post({ kind: 'ready' });
  });
})();
