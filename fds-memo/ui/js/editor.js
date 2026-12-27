// 메모 편집기: 입력, 자동완성, 금액 서식, [[링크]], 서식
import { codeOf } from './api.js';
import { flatten, rangeAt, serialize, restore, paint, infoRanges } from './doc.js';

const exec = (cmd, value) => document.execCommand(cmd, false, value);

export class Editor {
  /** hooks: onEdit(), onNew(), onSplit({html,text}), onLink(target), titles() */
  constructor(page, popup, hooks) {
    Object.assign(this, { page, popup, hooks, dict: [], auto: true, info: null, flat: null, composing: false });
    this.load('');
    page.addEventListener('mousedown', (e) => {
      if (e.target === page && this.editable) { e.preventDefault(); this.focus(true); }
    });
    popup.addEventListener('mousedown', (e) => {
      e.preventDefault();
      const i = [...popup.querySelectorAll('button')].indexOf(e.target.closest('button'));
      if (i >= 0) this.accept(i);
    });
    page.addEventListener('scroll', () => this.closePopup());
    document.addEventListener('selectionchange', () => this.onCaret());
  }

  // ── 불러오기 / 읽기 ──
  load(html, editable = true) {
    this.closePopup();
    this.editable = editable;
    // 메모마다 새 요소를 써서 실행 취소 기록이 다른 메모로 넘어가지 않게 한다.
    const el = document.createElement('div');
    el.className = 'editor';
    el.contentEditable = String(editable);
    el.spellcheck = false;
    el.setAttribute('role', 'textbox');
    el.setAttribute('aria-multiline', 'true');
    el.setAttribute('aria-label', '메모 내용');
    el.append(restore(html));
    this.el?.remove();
    this.el = el;
    this.page.append(el);
    this.page.scrollTop = 0;
    this.info = null;
    this.composing = false;
    this.converted = this.skip = null;
    this.refresh();
    el.addEventListener('compositionstart', () => { this.composing = true; });
    el.addEventListener('compositionend', () => { this.composing = false; this.afterCompose(); });
    el.addEventListener('beforeinput', () => this.keepLine());
    el.addEventListener('input', (e) => this.onInput(e));
    el.addEventListener('keydown', (e) => this.onKey(e));
    el.addEventListener('paste', (e) => this.onPaste(e));
    el.addEventListener('drop', (e) => e.preventDefault());
    el.addEventListener('click', (e) => { const l = this.linkAt(e); if (l && getSelection().isCollapsed) hooksLink(this, l); });
    el.addEventListener('mousemove', (e) => el.classList.toggle('over', !!this.linkAt(e)));
    el.addEventListener('blur', () => setTimeout(() => document.activeElement !== this.el && this.closePopup(), 0));
  }

  refresh() {
    this.flat = flatten(this.el);
    this.page.classList.toggle('blank', this.editable && !this.flat.text);
  }
  get text() { return this.flat.text; }
  get html() { return serialize(this.el); }

  focus(atEnd = false) {
    this.el.focus({ preventScroll: true });
    if (!atEnd) return;
    // 커서는 반드시 마지막 줄 '안쪽'에 둔다. 편집 영역 바로 아래에 두면 첫 글자의 한글 조합이 끊긴다.
    let n = this.el;
    while (n.lastChild) n = n.lastChild;
    if (n.nodeType === 3) getSelection().collapse(n, n.data.length);
    else if (n !== this.el) getSelection().collapse(n.parentNode, [...n.parentNode.childNodes].indexOf(n));
  }

  /** 글자 위치로 이동해 커서를 둔다. */
  select(s, e = s) {
    const r = rangeAt(this.flat, s, e);
    if (!r) return;
    this.focus();
    const sel = getSelection();
    sel.removeAllRanges();
    sel.addRange(r);
  }

  scrollTo(range) {
    const r = range.getBoundingClientRect(), p = this.page.getBoundingClientRect();
    if (r.top < p.top + 60 || r.bottom > p.bottom - 80) {
      this.page.scrollTop += r.top - p.top - p.height * 0.35;
    }
  }

  // ── 강조 ──
  applyInfo(info) {
    this.info = info;
    paint('editor', infoRanges(this.flat, info));
    this.links = info.links.map((l) => ({ target: l.raw, range: rangeAt(this.flat, l.s, l.e) })).filter((l) => l.range);
  }

  linkAt({ clientX: x, clientY: y }) {
    return this.links?.find(({ range }) =>
      [...range.getClientRects()].some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom));
  }

  // ── 입력 ──
  /** 전체 삭제 뒤에도 줄(<div>)이 하나는 남아 있게 한다. */
  keepLine() {
    if (this.composing || this.el.querySelector('div')) return;
    if (this.el.textContent) return;
    this.el.replaceChildren(restore(''));
    getSelection().collapse(this.el.firstChild, 0);
  }

  onInput(e) {
    this.converted = null;
    this.refresh();
    this.hooks.onEdit();
    // 자동 변환을 취소하면 되돌린 낱말이 선택된 채 남아, 이어서 입력할 때 지워진다.
    if (e.inputType === 'historyUndo') getSelection().collapseToEnd();
    if (this.composing || e.isComposing) return this.suggest();
    if (e.inputType === 'insertText' && e.data === ' ') {
      // 조합이 끝난 직후의 입력일 수 있으므로 한 박자 뒤에 바꾼다.
      setTimeout(() => !this.composing && this.convertWord(), 0);
      return this.closePopup();
    }
    if (e.inputType === 'insertText' && e.data === '[') this.closeBrackets();
    if (e.inputType === 'insertText' || e.inputType === 'insertCompositionText' || e.inputType.startsWith('delete')) this.suggest();
    else this.closePopup();
  }

  /** 커서 앞 글자들 (같은 텍스트 노드 안) */
  before() {
    const s = getSelection();
    if (!s.isCollapsed || s.focusNode?.nodeType !== 3 || !this.el.contains(s.focusNode)) return null;
    return { node: s.focusNode, end: s.focusOffset, text: s.focusNode.data.slice(0, s.focusOffset).replace(/\u00a0/g, ' ') };
  }

  /** 커서 앞의 length글자를 value로 바꾼다. 실행 취소에 남는다. */
  replaceBefore(length, value) {
    const b = this.before();
    if (!b) return;
    const r = new Range();
    r.setStart(b.node, b.end - length);
    r.setEnd(b.node, b.end);
    const s = getSelection();
    s.removeAllRanges();
    s.addRange(r);
    exec('insertText', value);
  }

  closeBrackets() {
    const b = this.before();
    if (!b?.text.endsWith('[[') || b.node.data.slice(b.end).startsWith(']]')) return;
    exec('insertText', ']]');
    const s = getSelection();
    s.modify('move', 'backward', 'character');
    s.modify('move', 'backward', 'character');
  }

  /** 띄어쓰기 직후: 약어를 정식 명칭으로, 숫자를 금액 표기로 */
  convertWord() {
    const b = this.before();
    const m = b && /(\S+) $/.exec(b.text);
    if (!m) return;
    const word = m[1];
    const skip = this.skip === word;
    this.skip = null;
    if (skip) return;
    const prev = /(\S+)\s+$/.exec(b.text.slice(0, m.index))?.[1];
    const noted = /^\s*\(/.test(b.node.data.slice(b.end)); // 뒤에 이미 (100만원)이 있다
    const to = (this.auto && this.dict.find(([a]) => a === word)?.[1]) || this.formatAccount(prev, word) || formatAmount(word, !noted);
    if (!to || to === word) return;
    this.replaceBefore(word.length + 1, to + ' ');
    this.converted = word;
  }

  /** 은행명 바로 뒤에 쓴 숫자를 그 은행의 계좌 형식으로: 신한은행 110123456789 → 110-123-456789 */
  formatAccount(bank = '', digits) {
    if (!/^\d{10,14}$/.test(digits)) return null;
    bank = bank.replace(/[:：)\]]+$/, '');
    const name = this.accounts[bank] ? bank : this.dict.find(([a]) => a === bank)?.[1];
    const parts = this.accounts[name]?.find((p) => p.reduce((a, b) => a + b) === digits.length);
    let at = 0;
    return parts ? parts.map((n) => digits.slice(at, at += n)).join('-') : null;
  }

  // ── 자동완성 창 ──
  suggest() {
    const b = this.before();
    if (!b) return this.closePopup();
    const link = /\[\[([^\[\]]*)$/.exec(b.text);
    if (link) {
      const q = link[1].toLowerCase();
      const items = this.hooks.titles().filter((t) => t.toLowerCase().includes(q)).slice(0, 8);
      return this.openPopup(link[1], items.map((t) => ({ label: t, value: t })), 'link');
    }
    if (!this.auto) return this.closePopup();
    const word = /[^\s\[\]]+$/.exec(b.text)?.[0];
    if (!word || this.dismissed === word) return this.closePopup();
    this.dismissed = null;
    const low = word.toLowerCase(), seen = new Set();
    const items = this.dict.filter(([a, full]) =>
      a.toLowerCase().startsWith(low) && full !== word && !seen.has(full) && seen.add(full)).slice(0, 8);
    this.openPopup(word, items.map(([a, full]) => ({ abbr: a, label: full, value: full })), 'abbr');
  }

  openPopup(word, items, kind) {
    if (!items.length) return this.closePopup();
    const b = this.before(), r = new Range();
    r.setStart(b.node, b.end - word.length);
    r.setEnd(b.node, b.end);
    const box = (word ? r : getSelection().getRangeAt(0)).getBoundingClientRect();
    const keep = this.menu?.word === word && this.menu.kind === kind ? this.menu.at : -1;
    this.menu = { word, items, kind, at: keep };
    this.popup.replaceChildren(...items.map((it) => {
      const btn = document.createElement('button');
      if (it.abbr) btn.append(Object.assign(document.createElement('span'), { textContent: it.abbr }));
      btn.append(Object.assign(document.createElement('b'), { textContent: it.label }));
      btn.setAttribute('role', 'option');
      btn.tabIndex = -1;
      return btn;
    }), Object.assign(document.createElement('footer'), {
      textContent: kind === 'link' ? 'Tab 선택 · ↑↓ 이동 · Esc 닫기'
        : items.some((i) => i.abbr === word) ? 'Space·Tab 변환 · ↑↓ 이동 · Esc 그대로 두기' : 'Tab 선택 · ↑↓ 이동 · Esc 닫기',
    }));
    this.popup.hidden = false;
    this.popup.children[keep]?.classList.toggle('on', keep >= 0);
    const p = this.popup.getBoundingClientRect();
    const top = box.bottom + 6 + p.height > innerHeight ? box.top - p.height - 6 : box.bottom + 6;
    this.popup.style.left = Math.min(box.left, innerWidth - p.width - 12) + 'px';
    this.popup.style.top = top + 'px';
  }

  closePopup() {
    this.menu = this.pending = null;
    this.popup.hidden = true;
  }

  move(step) {
    const m = this.menu, n = m.items.length;
    m.at = m.at < 0 ? (step > 0 ? 0 : n - 1) : (m.at + step + n) % n;
    this.popup.querySelectorAll('button').forEach((b, i) => b.classList.toggle('on', i === m.at));
  }

  accept(i) {
    const m = this.menu;
    if (!m) return;
    if (this.composing) {
      // 한글 조합 중에 누른 Tab/클릭: 조합이 끝나는 순간 적용한다.
      this.pending = i;
      setTimeout(() => { if (this.pending != null && this.composing) { this.el.blur(); this.focus(); } }, 40);
      return;
    }
    const b = this.before();
    const value = m.items[i].value;
    this.closePopup();
    if (!b) return;
    if (m.kind === 'link') {
      const typed = /\[\[([^\[\]]*)$/.exec(b.text)?.[1] ?? '';
      const closed = b.node.data.slice(b.end).startsWith(']]');
      this.replaceBefore(typed.length, value + (closed ? '' : ']]'));
      if (closed) { const s = getSelection(); s.modify('move', 'forward', 'character'); s.modify('move', 'forward', 'character'); }
    } else {
      this.replaceBefore(/[^\s\[\]]*$/.exec(b.text)[0].length, value);
    }
    this.closePopup();
  }

  afterCompose() {
    if (this.pending == null) return;
    const i = this.pending;
    this.pending = null;
    setTimeout(() => this.accept(i), 0);
  }

  onCaret() {
    if (!this.menu || this.composing) return;
    const b = this.before();
    if (!b || !b.text.endsWith(this.menu.word)) this.closePopup();
  }

  // ── 키 ──
  onKey(e) {
    if (!this.editable) return;
    const k = codeOf(e), composing = e.isComposing || e.keyCode === 229;
    // Windows 한글 입력기는 조합 중에 누른 키를 조합이 끝난 뒤 한 번 더 보낸다.
    if (!composing && this.handled?.k === k && e.timeStamp - this.handled.t < 100) {
      this.handled = null;
      return e.preventDefault();
    }
    this.handled = null;
    if (this.menu && !e.ctrlKey && !e.altKey) {
      // 한글 조합 중에는 e.key가 'Process'이므로 codeOf로 판단한다.
      if (k === 'ArrowDown' || k === 'ArrowUp') {
        e.preventDefault();
        if (composing) this.handled = { k, t: e.timeStamp };
        return this.move(k === 'ArrowDown' ? 1 : -1);
      }
      if (k === 'Tab' || ((k === 'Enter' || k === 'NumpadEnter') && this.menu.at >= 0)) {
        e.preventDefault();
        if (composing) this.handled = { k, t: e.timeStamp };
        return this.accept(Math.max(0, this.menu.at));
      }
      if (k === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        this.dismissed = this.skip = this.menu.word;
        return this.closePopup();
      }
    }
    if (composing) return;
    if (k === 'Backspace' && this.converted) {
      // 자동 변환 직후의 Backspace는 입력한 그대로 되돌린다.
      e.preventDefault();
      const word = this.converted;
      exec('undo');
      this.converted = null;
      this.skip = word;
      return;
    }
    if (k === 'Tab' && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      if (!e.shiftKey) exec('insertText', '\t');
    } else if (e.altKey && e.shiftKey && k === 'Enter') {
      e.preventDefault();
      this.split();
    }
  }

  onPaste(e) {
    e.preventDefault();
    const text = e.clipboardData.getData('text/plain').replace(/\r\n?/g, '\n').normalize('NFC');
    if (text) this.insert(text);
  }

  insert(text) {
    if (!text.includes('\n')) return exec('insertText', text);
    const t = document.createElement('div');
    for (const line of text.split('\n')) {
      const d = document.createElement('div');
      if (line) d.textContent = line; else d.append(document.createElement('br'));
      t.append(d);
    }
    exec('insertHTML', t.innerHTML);
  }

  /** 커서 뒤의 내용을 떼어 새 메모로 넘긴다. */
  split() {
    const s = getSelection();
    if (!s.rangeCount || !this.el.contains(s.focusNode)) return;
    const r = s.getRangeAt(0).cloneRange();
    r.setEnd(this.el, this.el.childNodes.length);
    const box = document.createElement('div');
    box.append(r.cloneContents());
    const text = flatten(box).text.trim();
    if (!text) return this.hooks.onNew();
    const html = serialize(box);
    s.removeAllRanges();
    s.addRange(r);
    exec('delete');
    this.hooks.onSplit({ html, text });
  }

  // ── 서식 ──
  format(cmd, value) {
    this.focus();
    exec('styleWithCSS', false);
    exec(cmd, value);
  }
  state(cmd) { return document.activeElement === this.el && document.queryCommandState(cmd); }
}

const hooksLink = (ed, l) => ed.hooks.onLink(l.target);

/** 1500000원 → 1,500,000원 (150만원). '원'이 없는 숫자는 계좌·고객번호일 수 있어 그대로 둔다. */
export function formatAmount(word, note = true) {
  const m = /^([1-9][\d,]*)원$/.exec(word);
  if (!m) return null;
  const n = Number(m[1].replace(/,/g, ''));
  if (n < 1000 || !Number.isSafeInteger(n)) return null;
  return `${n.toLocaleString('ko-KR')}원` + (note && n >= 10000 ? ` (${korean(n)}원)` : '');
}

/** 150000000 → 1억 5,000만 */
export function korean(n) {
  const out = [];
  for (const [unit, name] of [[1e12, '조'], [1e8, '억'], [1e4, '만'], [1, '']]) {
    const q = Math.floor(n / unit);
    if (q) out.push(q.toLocaleString('ko-KR') + name);
    n %= unit;
  }
  return out.join(' ');
}
