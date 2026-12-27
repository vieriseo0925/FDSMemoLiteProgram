// 메인 화면: 목록·검색·메모 열기·자동 저장
import { call, win, on, codeOf, lastFlush, h, icon, toast, fail, setTheme } from './api.js';
import { Editor } from './editor.js';
import { flatten, rangeAt, restore, paint, unpaint, infoRanges } from './doc.js';
import { openGraph, closeGraph } from './graph.js';
import { settingsDialog, helpDialog, stickyDialog, confirmDialog, datePopover, colorPopover, FONTS, SIZES } from './dialogs.js';

const $ = (id) => document.getElementById(id);
const PAGE = 200; // 목록을 한 번에 그리는 개수

const S = {
  rows: new Map(),
  /** 열려 있는 메모. 처음 저장되기 전에는 id가 null */
  doc: { id: null, row: null },
  get id() { return this.doc.id; },
  get row() { return this.doc.row; },
  results: null, sort: 'rank', range: '', trash: false, trashRows: [],
  view: 'edit', shown: PAGE, settings: {}, clock: null,
};
let ed;

// ─────────────── 시작 ───────────────
async function start() {
  const b = await call('bootstrap');
  S.settings = b.settings;
  S.boot = b;
  setTheme(S.settings.theme ?? 'dark');
  b.memos.forEach((r) => S.rows.set(r.id, r));

  ed = new Editor($('page'), $('popup'), {
    onEdit: edited,
    onNew: newMemo,
    onSplit: splitMemo,
    onLink: followLink,
    titles: () => [...S.rows.values()].filter((r) => r.id !== S.id && r.title).map((r) => r.title),
  });
  ed.dict = [...b.dict.banks, ...b.dict.phrases];
  ed.accounts = b.dict.accounts;
  $('on-top').setAttribute('aria-pressed', String(S.settings.always_on_top === '1'));
  setAuto(S.settings.autocomplete !== 'off');
  fillFonts();
  applyFont();
  if (S.settings.side_width) document.documentElement.style.setProperty('--side-w', S.settings.side_width + 'px');
  tick(b.clock);
  bind();

  const first = sorted()[0];
  if (first) await open(first.id); else newMemo();
  renderList();
  win('win_ready');
  ed.focus(true);

  setInterval(() => drawClock(), 1000);
  setInterval(() => call('clock').then(tick), 60_000);
}

// ─────────────── 시각 ───────────────
function tick(c) {
  S.clock = { ...c, skew: c.epoch_ms - Date.now() };
  drawClock();
}
function drawClock() {
  const kst = S.clock.source === 'kst';
  const t = new Date(Date.now() + S.clock.skew);
  const s = t.toLocaleTimeString('en-GB', kst ? { timeZone: 'Asia/Seoul' } : {});
  $('clock').textContent = `${kst ? '한국표준시' : 'Windows 시간'} ${s}`;
  $('clock').classList.toggle('windows', !kst);
  $('clock').title = kst ? `${S.clock.server} 기준. 눌러서 다시 동기화` : '표준시 서버에 연결할 수 없어 Windows 시간을 사용합니다. 눌러서 다시 시도';
  const day = today();
  if (S.day && S.day !== day) renderList(); // 자정이 지나면 '오늘' 묶음을 다시 그린다
  S.day = day;
}
function today(offset = 0) {
  const t = new Date(Date.now() + S.clock.skew + offset * 86400_000);
  return t.toLocaleDateString('sv-SE', S.clock.source === 'kst' ? { timeZone: 'Asia/Seoul' } : {});
}
const WEEK = '일월화수목금토';
const weekday = (d) => WEEK[new Date(d + 'T00:00:00').getDay()];
function dayLabel(d) {
  if (d === today()) return '오늘';
  if (d === today(-1)) return '어제';
  const [y, m, dd] = d.split('-').map(Number);
  return `${y === +today().slice(0, 4) ? '' : y + '년 '}${m}월 ${dd}일 (${weekday(d)})`;
}

// ─────────────── 목록 ───────────────
const byDate = (a, b) => b.pinned - a.pinned || b.memo_date.localeCompare(a.memo_date) || b.id - a.id;
const sorted = () => [...S.rows.values()].sort(byDate);

function currentRows() {
  if (S.trash) return S.trashRows;
  if (S.results) return S.results.items.filter((f) => !f.sticky).map((f) => S.rows.get(f.id)).filter(Boolean);
  return sorted();
}

const seg = (list) => list.map((s) => (s.hit ? h('mark', {}, s.t) : s.t));

function itemView(r, found) {
  const tags = r.keywords.slice(0, 3).map((k) => h(`span.tag.${k.tone}`, {}, k.label));
  const acct = r.account && h('span.num', {}, `${r.account.bank} ${r.account.raw}`.trim());
  const time = found || S.trash || r.pinned ? r.memo_date.slice(0, 10) : r.memo_date.slice(11, 16);
  return h('button.item' + (found ? '.found' : ''), { 'data-id': r.id, 'aria-selected': String(r.id === S.id), title: '' },
    h('div.l1', {}, h('span.t', {}, found?.title.length ? seg(found.title) : r.title || '제목 없음'), h('time', {}, time)),
    h('div.l2', {}, found ? seg(found.snippet) : r.preview),
    (tags.length > 0 || acct || r.stickies > 0) && h('div.l3', {}, tags, acct, r.stickies > 0 && icon('note')));
}

function renderList() {
  const box = $('list'), out = [], top = box.scrollTop;
  const R = S.results;
  if (R && !S.trash) {
    if (R.invalid.length) out.push(h('div.notice', {}, `이해하지 못한 조건은 빼고 찾았습니다: ${R.invalid.join(', ')}`));
    if (R.relaxed) out.push(h('div.notice', {}, '정확히 일치하는 결과가 없어 비슷한 결과를 보여 드립니다.'));
    for (const f of R.items) {
      if (f.sticky) {
        out.push(h('button.item.found', { 'data-sticky': f.id },
          h('div.l1', {}, h('span.t', {}, seg(f.title)), icon('note')), h('div.l2', {}, seg(f.snippet))));
      } else if (S.rows.has(f.id)) out.push(itemView(S.rows.get(f.id), f));
    }
    if (!R.items.length) out.push(h('div.empty', {}, '찾는 메모가 없습니다.', h('br'), h('button.link', { onclick: helpDialog }, '검색 도움말 보기')));
    if (R.total > R.items.length) out.push(h('button.link', { onclick: () => search(R.items.length + PAGE) }, `${R.total - R.items.length}건 더 보기`));
    $('count').textContent = `검색 결과 ${R.total}건`;
  } else {
    const rows = currentRows();
    let group = null;
    for (const r of rows.slice(0, S.shown)) {
      const g = S.trash ? null : r.pinned ? '고정' : dayLabel(r.memo_date.slice(0, 10));
      if (g !== group) { out.push(h('div.group', {}, g)); group = g; }
      out.push(itemView(r));
    }
    if (rows.length > S.shown) out.push(h('button.link', { id: 'more' }, `${rows.length - S.shown}건 더 보기`));
    if (!rows.length) out.push(h('div.empty', {}, S.trash ? '휴지통이 비어 있습니다.' : '첫 메모를 입력해 보세요.'));
    $('count').textContent = S.trash ? `휴지통 ${rows.length}건` : `메모 ${rows.length}건`;
  }
  box.replaceChildren(...out);
  box.scrollTop = top;
  $('sort').hidden = !R || S.trash;
  $('sort').textContent = S.sort === 'rank' ? '관련도순' : '최신순';
  $('trash-back').hidden = !S.trash;
  $('trash-empty').hidden = !S.trash || !S.trashRows.length;
  $('read').hidden = S.trash;
  $('nav-trash').setAttribute('aria-pressed', String(S.trash));
}

function markSelected(scroll) {
  for (const el of $('list').querySelectorAll('.item')) {
    const mine = +el.dataset.id === S.id;
    el.setAttribute('aria-selected', String(mine));
    if (mine && scroll) el.scrollIntoView({ block: 'nearest' });
  }
}

async function step(d) {
  await flush();
  const items = [...$('list').querySelectorAll('.item[data-id]')];
  const from = going ?? S.id; // 키를 연달아 누르면 여는 중인 메모에서 이어 간다
  const i = items.findIndex((el) => +el.dataset.id === from);
  const el = items[i < 0 ? (d > 0 ? 0 : items.length - 1) : Math.min(items.length - 1, Math.max(0, i + d))];
  if (el && +el.dataset.id !== from) return open(+el.dataset.id, { scroll: true });
}

// ─────────────── 메모 열기·저장 ───────────────
let opening = 0, going = null;
async function open(id, { scroll, focus } = {}) {
  const token = ++opening;
  going = id;
  await flush();
  const m = await call('get', { id });
  if (token !== opening) return;
  flush(); // 불러오는 사이에 입력한 글자까지 이전 메모에 저장한다
  setView('edit');
  S.doc = { id, row: m };
  going = null;
  ed.load(m.html, !S.trash);
  drawHead();
  await analyzeNow();
  await highlightFind(true);
  markSelected(scroll);
  if (focus) ed.focus();
}

function newMemo() {
  // 바로 이어서 입력해도 새 메모에 들어가도록, 기다리지 않고 화면부터 바꾼다.
  flush();
  opening++;
  going = null;
  if (S.trash) showTrash(false);
  if (S.results || S.range) clearSearch();
  setView('edit');
  S.doc = { id: null, row: null };
  ed.load('');
  drawHead();
  analyzeNow();
  highlightFind();
  markSelected();
  $('list').scrollTop = 0;
  ed.focus(true);
}

async function splitMemo({ html, text }) {
  await flush();
  const row = await call('save', { id: null, html, text });
  putRow(row);
  await open(row.id, { scroll: true, focus: true });
  toast('커서 뒤의 내용을 새 메모로 나눴습니다.');
}

function putRow(row) {
  S.rows.set(row.id, row);
  if (row.id === S.id) S.doc.row = { ...S.row, ...row };
  renderList();
}

let dirty = false, timer = 0, firstEdit = 0, saving = Promise.resolve(), analyzeTimer = 0;
function edited() {
  if (!dirty) firstEdit = Date.now();
  dirty = true;
  drawSaved('저장 중…');
  const wait = +(S.settings.autosave_ms ?? 700);
  clearTimeout(timer);
  timer = setTimeout(flush, Math.max(0, Math.min(wait, firstEdit + wait * 4 - Date.now())));
  clearTimeout(analyzeTimer);
  analyzeTimer = setTimeout(() => analyzeNow().then(() => highlightFind()), 180);
  drawStats();
}

/** 지금까지 쓴 내용을 떠서 저장 순서에 넣는다. 저장은 한 번에 하나씩 차례로 한다. */
function flush() {
  clearTimeout(timer);
  if (dirty) {
    dirty = false;
    const { doc } = S, { html, text } = ed;
    saving = saving.then(() => store(doc, html, text));
  }
  return saving;
}

async function store(doc, html, text) {
  const shown = () => doc === S.doc;
  if (doc.id == null && !text.trim()) return shown() && !dirty && drawSaved('');
  try {
    const row = await call('save', { id: doc.id, html, text });
    doc.id = row.id;
    doc.row = { ...doc.row, ...row };
    putRow(row);
    if (shown()) {
      drawHead();
      if (dirty) drawSaved('저장 중…');
    }
  } catch (e) {
    fail('저장하지 못했습니다')(e);
    if (!shown()) return void setTimeout(() => { saving = saving.then(() => store(doc, html, text)); }, 5000);
    drawSaved('저장 실패', true);
    dirty = true;
    clearTimeout(timer);
    timer = setTimeout(flush, 5000);
  }
}

function drawSaved(text, bad) {
  $('saved').textContent = text;
  $('saved').classList.toggle('fail', !!bad);
}

function drawHead() {
  const r = S.row, d = r?.memo_date;
  const btn = $('date');
  btn.querySelector('b').textContent = d ? `${d.slice(0, 10)} (${weekday(d.slice(0, 10))}) ${d.slice(11, 16)}` : `${today()} (${weekday(today())})`;
  btn.querySelector('span').textContent = r?.date_fixed ? '고정' : '자동';
  btn.classList.toggle('fixed', !!r?.date_fixed);
  btn.disabled = S.trash;
  $('created').textContent = r && r.created_at.slice(0, 16) !== d.slice(0, 16) ? `작성 ${r.created_at.slice(0, 16)}` : '';
  $('pin').setAttribute('aria-pressed', String(!!r?.pinned));
  $('memo-actions').hidden = S.trash;
  $('trash-actions').hidden = !S.trash || !r;
  $('toolbar').hidden = S.trash;
  drawSaved(S.trash ? '' : r ? `저장됨 ${r.updated_at.slice(11, 19)}` : '');
  drawStats();
}

function drawStats() {
  const t = ed.text;
  for (const id of ['pin', 'add-sticky', 'copy', 'del']) $(id).disabled = !S.row && !t.trim();
  $('stats').textContent = t.trim() ? `${t.replace(/\s/g, '').length.toLocaleString()}자 · ${t.split('\n').length}줄` : '';
}

// ─────────────── 본문 분석 ───────────────
async function analyzeNow() {
  const el = ed.el, text = ed.text;
  const info = await call('analyze', { id: S.id, text });
  if (el !== ed.el || text !== ed.text) return; // 그 사이에 내용이 바뀌었으면 다음 분석에 맡긴다
  ed.applyInfo(info);
  drawFacts(info);
}

const won = (n) => n.toLocaleString() + '원';
async function copyText(text, what) {
  await navigator.clipboard.writeText(text);
  toast(`${what} 복사했습니다: ${text}`);
}

function drawFacts(info) {
  const out = [], seen = new Set();
  const once = (k) => !seen.has(k) && seen.add(k);
  for (const a of info.accounts) {
    if (!once(a.digits)) continue;
    const n = info.seen[a.digits];
    out.push(h('span.fact', {},
      h('button', { title: '눌러서 복사', onclick: () => copyText(a.raw, '계좌번호를') }, h('em', {}, a.bank || '계좌'), h('span.num', {}, a.raw)),
      n > 0 && h('button', { title: '같은 계좌가 나온 메모 찾기', onclick: () => searchFor(`계좌:${a.digits}`) }, `다른 메모 ${n}건`)));
  }
  const copyable = (label, raw, what) => once(raw) && out.push(h('span.fact', {},
    h('button', { title: '눌러서 복사', onclick: () => copyText(raw, what) }, h('em', {}, label), h('span.num', {}, raw))));
  info.customers.forEach((c) => copyable('고객번호', c.raw, '고객번호를'));
  info.phones.forEach((c) => copyable('전화', c.raw, '전화번호를'));
  const amounts = [...new Set(info.amounts.map((a) => a.value))];
  amounts.slice(0, 5).forEach((v) => copyable('금액', won(v), '금액을'));
  if (amounts.length > 5) out.push(h('span.muted', {}, `외 ${amounts.length - 5}건`));
  info.backlinks.forEach((b) => out.push(h('span.fact', {}, h('button', { onclick: () => open(b.id, { scroll: true }) }, h('em', {}, '이 메모를 링크'), b.title || '제목 없음'))));
  if (S.row?.stickies) out.push(h('span.fact', {}, h('button', { onclick: () => stickyDialog({ memoId: S.id, open, onChange: reloadRows }) }, h('em', {}, '포스트잇'), `${S.row.stickies}개`)));
  if (!out.length) out.push(h('span.muted', {}, '계좌번호, 고객번호, 금액을 적으면 여기에 모아 보여 줍니다.'));
  $('facts').hidden = S.trash;
  $('facts').replaceChildren(...out);
  if (ed.menu) ed.suggest(); // 줄 수가 바뀌어 본문이 밀렸으면 제안 창도 옮긴다
}

async function followLink(target) {
  const id = await call('resolve_link', { target });
  if (id != null && id !== S.id) return open(id, { scroll: true });
  searchFor(target);
  toast(`‘${target}’ 제목의 메모가 없어 검색했습니다.`);
}

// ─────────────── 검색 ───────────────
const quote = (v) => (/\s/.test(v) ? `"${v.replace(/"/g, '')}"` : v);

/** 검색창 + 상세 검색 + 기간 버튼을 하나의 검색식으로 합친다. */
function fullQuery() {
  const f = Object.fromEntries([...new FormData($('filters'))].map(([k, v]) => [k, v.trim()]));
  const q = [$('q').value.trim()];
  for (const k of ['우체국', '상대', '고객']) if (f[k]) q.push(`${k}:${quote(f[k])}`);
  if (f.from || f.to) q.push(`날짜:${f.from}~${f.to}`);
  else if (S.range) q.push(`날짜:${S.range}`);
  if (f.min || f.max) q.push(`금액:${quote(`${f.min}~${f.max}`)}`);
  if (f.not) q.push(...f.not.split(/\s+/).map((w) => '-' + w));
  return q.filter(Boolean).join(' ');
}

let searchTimer = 0, searchNo = 0;
const searchSoon = () => { clearTimeout(searchTimer); searchTimer = setTimeout(search, 60); };

async function search(limit) {
  clearTimeout(searchTimer);
  const query = fullQuery(), no = ++searchNo;
  const filtered = [...new FormData($('filters')).values()].some((v) => v.trim());
  $('q-clear').hidden = !$('q').value && !filtered;
  $('q-more').setAttribute('aria-pressed', String(filtered));
  for (const b of $('ranges').children) b.setAttribute('aria-pressed', String(b.dataset.range === S.range));
  if (S.trash && query) await showTrash(false);
  if (query) await flush(); // 방금 쓴 내용도 검색되게 한다
  const results = query ? await call('search', { query, sort: S.sort, limit: typeof limit === 'number' ? limit : PAGE }) : null;
  if (no !== searchNo) return;
  S.results = results;
  S.shown = PAGE;
  if (typeof limit !== 'number') $('list').scrollTop = 0;
  renderList();
  if (S.view === 'read') renderRead(); else highlightFind();
}

function searchFor(text) {
  $('filters').reset();
  S.range = '';
  $('q').value = text;
  return search();
}
function clearSearch() {
  searchFor('');
}

// ── 열린 메모 안에서 찾은 위치 ──
let finds = [], findAt = -1;
async function highlightFind(jump) {
  const query = S.results ? fullQuery() : '';
  const el = ed.el, flat = ed.flat;
  const ranges = query ? await call('find', { query, text: ed.text }) : [];
  if (el !== ed.el || flat !== ed.flat) return;
  finds = ranges.map(([s, e]) => rangeAt(flat, s, e)).filter(Boolean);
  findAt = jump && finds.length ? 0 : Math.min(findAt, finds.length - 1);
  drawFinds(jump);
}
function drawFinds(scroll) {
  paint('find', { find: finds, 'find-now': findAt >= 0 ? [finds[findAt]] : [] });
  $('finder').hidden = !finds.length;
  $('find-count').textContent = findAt >= 0 ? `${findAt + 1} / ${finds.length}` : `${finds.length}곳`;
  if (scroll && findAt >= 0) ed.scrollTo(finds[findAt]);
}
function nextFind(d) {
  if (!finds.length) return;
  findAt = findAt < 0 ? (d > 0 ? 0 : finds.length - 1) : (findAt + d + finds.length) % finds.length;
  drawFinds(true);
}

// ─────────────── 이어보기 / 그래프 / 휴지통 ───────────────
function setView(v) {
  if (S.view === v) return;
  if (S.view === 'graph') closeGraph();
  if (S.view === 'read') { unpaint('read'); $('read-view').replaceChildren(); }
  S.view = v;
  for (const k of ['edit', 'read', 'graph']) $(k + '-view').hidden = k !== v;
  $('read').setAttribute('aria-pressed', String(v === 'read'));
  $('nav-graph').setAttribute('aria-pressed', String(v === 'graph'));
  if (v !== 'edit') unpaint('editor'), unpaint('find');
  $('stats').hidden = v !== 'edit';
}

let readNo = 0;
async function renderRead(from = 0) {
  const no = from ? readNo : ++readNo;
  const rows = currentRows(), box = $('read-view');
  if (!from) { box.replaceChildren(); box.scrollTop = 0; box.sets = {}; }
  box.querySelector('.link')?.remove();
  const query = S.results ? fullQuery() : '';
  for (const r of rows.slice(from, from + 20)) {
    const m = await call('get', { id: r.id });
    const body = h('div.editor', {});
    body.append(restore(m.html));
    const flat = flatten(body);
    const [info, hits] = await Promise.all([call('analyze', { id: r.id, text: flat.text }), query ? call('find', { query, text: flat.text }) : []]);
    if (no !== readNo || S.view !== 'read') return;
    box.append(h('article.card', { onclick: () => getSelection().isCollapsed && open(r.id, { scroll: true, focus: true }) },
      h('header', {}, `${m.memo_date.slice(0, 16)}`, r.keywords.slice(0, 3).map((k) => h(`span.tag.${k.tone}`, {}, k.label))), body));
    const sets = infoRanges(flat, info);
    sets.find = hits.map(([s, e]) => rangeAt(flat, s, e)).filter(Boolean);
    for (const [k, v] of Object.entries(sets)) (box.sets[k] ??= []).push(...v);
  }
  paint('read', box.sets);
  if (rows.length > from + 20) box.append(h('button.link', { onclick: () => renderRead(from + 20) }, `${rows.length - from - 20}건 더 보기`));
  if (!rows.length) box.append(h('div.empty', {}, '보여 줄 메모가 없습니다.'));
}

async function toggleRead() {
  await flush();
  if (S.view === 'read') return S.id ? open(S.id) : newMemo();
  setView('read');
  renderRead();
}

async function toggleGraph() {
  await flush();
  if (S.view === 'graph') return S.id ? open(S.id) : newMemo();
  setView('graph');
  openGraph($('graph-view'), await call('graph'), { open: (id) => open(id, { scroll: true }), search: (w) => { setView('edit'); searchFor(w); } });
}

async function showTrash(yes) {
  await flush();
  S.trash = yes;
  S.shown = PAGE;
  if (yes) {
    S.trashRows = await call('list', { trash: true });
    setView('edit');
    renderList();
    if (S.trashRows[0]) return open(S.trashRows[0].id);
    S.doc = { id: null, row: null };
    ed.load('', false);
    drawHead();
    $('facts').hidden = true;
  } else {
    S.trashRows = [];
    renderList();
  }
}
async function leaveTrash() {
  await showTrash(false);
  const first = sorted()[0];
  if (first) await open(first.id, { scroll: true }); else newMemo();
}

async function reloadRows() {
  const list = await call('list');
  S.rows = new Map(list.map((r) => [r.id, r]));
  if (S.id != null && S.rows.has(S.id)) S.doc.row = { ...S.row, ...S.rows.get(S.id) };
  renderList();
  if (S.view === 'edit' && !S.trash) { drawHead(); if (ed.info) drawFacts({ ...ed.info }); }
}

async function trashMemo() {
  await flush();
  if (S.id == null) return;
  const id = S.id, rows = currentRows(), i = rows.findIndex((r) => r.id === id);
  await call('trash', { id });
  S.rows.delete(id);
  if (S.results) await search();
  renderList();
  const next = rows[i + 1] ?? rows[i - 1];
  if (next) await open(next.id, { scroll: true }); else await newMemo();
  toast('휴지통으로 옮겼습니다.', { action: '실행 취소', run: async () => { await call('restore', { id }); await reloadRows(); open(id, { scroll: true }); } });
}

// ─────────────── 서식·설정 ───────────────
function fillFonts() {
  $('font').append(...FONTS.map((f) => h('option', { value: f }, f)));
  $('size').append(...SIZES.map((n) => h('option', { value: String(n) }, String(n))));
}
function applyFont() {
  const font = S.settings.font_family ?? FONTS[0], size = S.settings.font_size ?? '12';
  const st = document.documentElement.style;
  st.setProperty('--memo-font', `"${font}"`);
  st.setProperty('--memo-size', size + 'pt');
  $('font').value = font;
  $('size').value = size;
}
export function setSetting(key, value) {
  S.settings[key] = String(value);
  if (key === 'theme') setTheme(value);
  if (key.startsWith('font_')) applyFont();
  return call('set_setting', { key, value: String(value) }).catch(fail('설정을 저장하지 못했습니다'));
}
function setAuto(on) {
  ed.auto = on;
  ed.closePopup();
  $('auto').setAttribute('aria-checked', String(on));
}
function zoom(d) {
  const i = SIZES.indexOf(+(S.settings.font_size ?? 12));
  const n = SIZES[Math.min(SIZES.length - 1, Math.max(0, i + d))];
  if (n) setSetting('font_size', n);
}
const settings = () => settingsDialog({
  boot: S.boot, settings: S.settings, clock: S.clock, set: setSetting,
  sync: async () => { tick(await call('sync_clock')); return S.clock; },
  imported: async () => { await reloadRows(); },
});

// ─────────────── 이벤트 연결 ───────────────
function bind() {
  const click = (id, fn) => $(id).addEventListener('click', fn);
  click('new', newMemo);
  click('q-clear', () => { clearSearch(); $('q').focus(); });
  click('q-more', () => {
    const f = $('filters');
    f.hidden = !f.hidden;
    $('q-more').setAttribute('aria-expanded', String(!f.hidden));
    if (!f.hidden) f.elements[0].focus();
  });
  click('f-help', helpDialog);
  click('sort', () => { S.sort = S.sort === 'rank' ? 'date' : 'rank'; search(); });
  click('read', toggleRead);
  click('nav-sticky', () => stickyDialog({ open, onChange: reloadRows }));
  click('nav-graph', toggleGraph);
  click('nav-trash', () => (S.trash ? leaveTrash() : showTrash(true)));
  click('trash-back', leaveTrash);
  click('nav-settings', settings);
  click('find-prev', () => nextFind(-1));
  click('find-next', () => nextFind(1));
  click('clock', async () => {
    tick(await call('sync_clock'));
    toast(S.clock.source === 'kst' ? '한국표준시와 동기화했습니다.' : '표준시 서버에 연결할 수 없어 Windows 시간을 사용합니다.');
  });

  $('q').addEventListener('input', searchSoon);
  $('filters').addEventListener('input', () => { if ($('filters').from.value || $('filters').to.value) S.range = ''; searchSoon(); });
  $('filters').addEventListener('reset', () => setTimeout(search, 0));
  $('filters').addEventListener('submit', (e) => { e.preventDefault(); search(); });
  $('ranges').addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    S.range = b.dataset.range;
    $('filters').from.value = $('filters').to.value = '';
    search();
  });
  $('q').addEventListener('keydown', async (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); step(e.key === 'ArrowDown' ? 1 : -1); }
    else if (e.key === 'Enter') {
      e.preventDefault();
      await search();
      const rows = currentRows();
      if (!rows.length) return;
      if (!rows.some((r) => r.id === S.id)) await open(rows[0].id, { scroll: true });
      setView('edit');
      if (finds.length) { getSelection().removeAllRanges(); getSelection().addRange(finds[Math.max(0, findAt)].cloneRange()); getSelection().collapseToEnd(); }
      ed.focus();
    }
  });

  $('list').addEventListener('click', (e) => {
    if (e.target.closest('#more')) { S.shown += PAGE * 2; return renderList(); }
    const el = e.target.closest('.item');
    if (el?.dataset.sticky) win('sticky_open', { id: +el.dataset.sticky });
    else if (el) open(+el.dataset.id).catch(fail('메모를 열지 못했습니다'));
  });

  // 방금 쓰기 시작해 아직 저장되지 않은 메모에도 되도록 먼저 저장한다.
  const onMemo = (id, fn) => click(id, async () => { await flush(); if (S.id != null) await fn(); });
  onMemo('date', () => datePopover($('date'), S.row, today(), async (date) => {
    await flush();
    putRow(await call('set_date', { id: S.id, date }));
    drawHead();
  }));
  onMemo('pin', async () => { putRow(await call('set_pinned', { id: S.id, pinned: !S.row.pinned })); drawHead(); });
  click('copy', () => navigator.clipboard.writeText(ed.text).then(() => toast('메모 전체를 복사했습니다.')));
  click('del', trashMemo);
  onMemo('add-sticky', async () => {
    const s = await call('sticky_create', { memo_id: S.id });
    await reloadRows();
    win('sticky_open', { id: s.id });
  });
  click('restore', async () => { const id = S.id; await call('restore', { id }); await reloadRows(); await showTrash(false); await open(id, { scroll: true }); toast('메모를 복원했습니다.'); });
  click('purge', async () => {
    if (!await confirmDialog('이 메모를 완전히 삭제할까요?', '삭제한 메모는 되돌릴 수 없습니다.', '완전히 삭제')) return;
    await call('purge', { id: S.id });
    showTrash(true);
  });
  click('trash-empty', async () => {
    if (!await confirmDialog(`휴지통의 메모 ${S.trashRows.length}건을 모두 삭제할까요?`, '삭제한 메모는 되돌릴 수 없습니다.', '휴지통 비우기')) return;
    await call('purge', { id: null });
    showTrash(true);
  });

  // 서식: 버튼을 눌러도 본문의 선택이 풀리지 않게 한다
  $('toolbar').addEventListener('mousedown', (e) => e.target.closest('button') && e.preventDefault());
  for (const b of $('toolbar').querySelectorAll('[data-cmd]')) b.addEventListener('click', () => ed.format(b.dataset.cmd));
  click('color', () => {
    const sel = getSelection();
    const keep = sel.rangeCount && ed.el.contains(sel.anchorNode) ? sel.getRangeAt(0).cloneRange() : null;
    colorPopover($('color'), (c) => {
      if (keep) { sel.removeAllRanges(); sel.addRange(keep); }
      ed.format('foreColor', c ?? '#000000');
    });
  });
  $('font').addEventListener('change', (e) => { setSetting('font_family', e.target.value); ed.focus(); });
  $('size').addEventListener('change', (e) => { setSetting('font_size', e.target.value); ed.focus(); });
  click('on-top', async () => {
    const on = S.settings.always_on_top !== '1';
    await setSetting('always_on_top', on ? '1' : '0');
    $('on-top').setAttribute('aria-pressed', String(on));
    await win('win_on_top', { onTop: on });
  });
  click('auto', () => { setAuto(!ed.auto); setSetting('autocomplete', ed.auto ? 'on' : 'off'); });
  document.addEventListener('selectionchange', () => {
    for (const b of $('toolbar').querySelectorAll('[data-cmd]')) b.setAttribute('aria-pressed', String(ed.state(b.dataset.cmd)));
  });

  document.addEventListener('keydown', onShortcut);
  addEventListener('wheel', (e) => { if (e.ctrlKey) { e.preventDefault(); zoom(e.deltaY < 0 ? 1 : -1); } }, { passive: false });
  document.addEventListener('contextmenu', (e) => { if (!e.target.closest('.editor, input')) e.preventDefault(); });
  addEventListener('blur', flush);
  document.addEventListener('visibilitychange', flush);
  addEventListener('beforeunload', flush);
  dragWidth();

  on('flush', () => lastFlush(flush));
  on('clock', tick);
  on('open-memo', (id) => open(id, { scroll: true }));
  on('notice', (text) => { toast(text); reloadRows(); });
}

function onShortcut(e) {
  if (e.isComposing || e.keyCode === 229) {
    if (e.altKey && codeOf(e) === 'Enter') e.preventDefault();
    return;
  }
  const c = e.ctrlKey, k = codeOf(e);
  const hit = (fn) => { e.preventDefault(); fn(); };
  if (document.querySelector('dialog[open]')) { if (k === 'F5' || (c && 'KeyR KeyP KeyF KeyG KeyJ KeyU'.includes(k))) e.preventDefault(); return; }
  if (e.altKey && !e.shiftKey && (k === 'Enter' || k === 'NumpadEnter')) hit(newMemo);
  else if (e.altKey && (k === 'ArrowUp' || k === 'ArrowDown')) hit(() => step(k === 'ArrowDown' ? 1 : -1));
  else if (c && k === 'KeyN') hit(newMemo);
  else if (c && k === 'KeyS') hit(() => flush().then(() => S.row && toast('저장했습니다.')));
  else if (c && (k === 'KeyF' || k === 'KeyK')) hit(() => { $('q').focus(); $('q').select(); });
  else if (k === 'F3' || (c && k === 'KeyG')) hit(() => nextFind(e.shiftKey ? -1 : 1));
  else if (c && (k === 'Equal' || k === 'NumpadAdd')) hit(() => zoom(1));
  else if (c && (k === 'Minus' || k === 'NumpadSubtract')) hit(() => zoom(-1));
  else if (k === 'F1') hit(helpDialog);
  else if (k === 'F5' || (c && 'KeyR KeyP KeyJ KeyU KeyD'.split(' ').includes(k))) e.preventDefault(); // 브라우저 기본 동작 막기
  else if (k === 'Escape' && !document.querySelector('.popover')) {
    if (S.results || $('q').value) hit(clearSearch);
    else if (S.view !== 'edit') hit(() => (S.view === 'read' ? toggleRead() : toggleGraph()));
    ed.focus();
  }
}

function dragWidth() {
  const bar = $('resizer');
  bar.addEventListener('pointerdown', (e) => {
    bar.setPointerCapture(e.pointerId);
    bar.classList.add('drag');
    let w = 0;
    const move = (ev) => {
      w = Math.round(Math.min(560, Math.max(260, ev.clientX), innerWidth - 480));
      document.documentElement.style.setProperty('--side-w', w + 'px');
    };
    bar.addEventListener('pointermove', move);
    bar.addEventListener('pointerup', () => {
      bar.removeEventListener('pointermove', move);
      bar.classList.remove('drag');
      if (w) setSetting('side_width', w);
    }, { once: true });
  });
}

addEventListener('unhandledrejection', (e) => fail('처리하지 못했습니다')(e.reason));
start().catch((e) => { win('win_ready'); fail('시작하지 못했습니다')(e); });
