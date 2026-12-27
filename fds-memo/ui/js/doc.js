// 편집 영역의 DOM ↔ 글자 위치 ↔ 저장용 HTML 변환, 본문 강조

const BLOCK = new Set(['DIV', 'P', 'LI', 'UL', 'OL', 'H1', 'H2', 'H3', 'PRE', 'BLOCKQUOTE']);

/** DOM을 줄 단위로 훑는다. text(node)와 newline()을 차례로 부른다. */
function walk(root, onText, onNewline) {
  let started = false, open = false;
  const line = () => { if (!open) { if (started) onNewline(); started = open = true; } };
  (function visit(el) {
    for (const n of el.childNodes) {
      if (n.nodeType === 3) { if (n.data) { line(); onText(n); } }
      else if (n.nodeName === 'BR') { line(); open = false; }
      else if (BLOCK.has(n.nodeName)) { open = false; visit(n); open = false; }
      else visit(n);
    }
  })(root);
}

/** 본문 텍스트와, 글자 위치를 DOM으로 되돌릴 지도를 만든다. */
export function flatten(root) {
  let text = '';
  const map = [];
  walk(root, (n) => { map.push({ n, at: text.length }); text += n.data; }, () => { text += '\n'; });
  return { text: text.replace(/\u00a0/g, ' '), map };
}

export function rangeAt({ map }, s, e) {
  const find = (pos, end) => {
    let lo = 0, hi = map.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (end ? map[mid].at < pos : map[mid].at <= pos) lo = mid; else hi = mid - 1;
    }
    const m = map[lo];
    return m && [m.n, Math.min(Math.max(pos - m.at, 0), m.n.data.length)];
  };
  const a = find(s, false), b = find(e, true);
  if (!a || !b) return null;
  const r = new Range();
  r.setStart(...a);
  r.setEnd(...b);
  return r;
}

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

function hex(color) {
  if (/^#[0-9a-f]{6}$/i.test(color)) return color.toLowerCase();
  const m = /^rgb\((\d+), (\d+), (\d+)\)$/.exec(color);
  return m ? '#' + m.slice(1).map((v) => (+v).toString(16).padStart(2, '0')).join('') : null;
}

function marks(node, root) {
  let b = 0, i = 0, u = 0, c = null;
  for (let el = node.parentElement; el && el !== root; el = el.parentElement) {
    const t = el.nodeName;
    if (t === 'B' || t === 'STRONG') b = 1;
    else if (t === 'I' || t === 'EM') i = 1;
    else if (t === 'U') u = 1;
    c ??= t === 'FONT' && el.color ? hex(el.color) : el.style.color ? hex(el.style.color) : null;
  }
  // 검정에 가까운 색은 기본색과 같다. 저장해 두면 어두운 테마에서 보이지 않는다.
  if (c && parseInt(c.slice(1), 16) !== 0xffffff && [1, 3, 5].every((k) => parseInt(c.slice(k, k + 2), 16) < 0x28)) c = null;
  return [b && 'b', i && 'i', u && 'u', c && `font color="${c}"`].filter(Boolean);
}

/** 굵게·기울임·밑줄·색만 남긴 깨끗한 HTML. 한 줄이 <div> 하나다. */
export function serialize(root) {
  const lines = [[]];
  walk(root, (n) => {
    const m = marks(n, root), key = m.join();
    const line = lines.at(-1), last = line.at(-1);
    if (last?.key === key) last.t += n.data;
    else line.push({ key, m, t: n.data });
  }, () => lines.push([]));
  return lines.map((l) => {
    const html = l.map(({ m, t }) =>
      m.map((x) => `<${x}>`).join('') + esc(t.replace(/\u00a0/g, ' ')) + m.map((x) => `</${x.split(' ')[0]}>`).reverse().join('')).join('');
    return `<div>${html || '<br>'}</div>`;
  }).join('');
}

/** 저장된 HTML을 안전하게 불러온다. (허용한 태그 외에는 모두 글자로만 남는다) */
export function restore(html) {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  const t = document.createElement('template');
  t.innerHTML = html ? serialize(doc.body) : '<div><br></div>';
  return t.content;
}

// ── 강조 (CSS Custom Highlight) ──
const owners = new Map();

/** owner가 칠할 강조를 통째로 바꾼다. sets: { 이름: [Range, ...] } */
export function paint(owner, sets) {
  owners.set(owner, sets);
  const names = new Set([...CSS.highlights.keys(), ...Object.keys(sets)]);
  for (const name of names) {
    const ranges = [...owners.values()].flatMap((s) => s[name] ?? []);
    if (!ranges.length) { CSS.highlights.delete(name); continue; }
    const hl = new Highlight(...ranges);
    hl.priority = name === 'find-now' ? 3 : name === 'find' ? 2 : name.startsWith('kw-') ? 1 : 0;
    CSS.highlights.set(name, hl);
  }
}
export const unpaint = (owner) => paint(owner, {});

/** Rust의 분석 결과를 강조 범위로 바꾼다. */
export function infoRanges(flat, info) {
  const sets = {};
  const add = (name, list) => {
    for (const x of list) { const r = rangeAt(flat, x.s, x.e); if (r) (sets[name] ??= []).push(r); }
  };
  for (const k of info.keywords) add('kw-' + k.tone, [k]);
  add('account', info.accounts);
  add('amount', info.amounts);
  add('link', info.links);
  return sets;
}
