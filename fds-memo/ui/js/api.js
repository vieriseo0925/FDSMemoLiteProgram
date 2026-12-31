// Rust와의 통신. EXE 안에서는 Tauri로, 개발 서버(cargo run --example devserver)에서는 HTTP로 부른다.
const T = window.__TAURI__;

/** 저장·검색 등 데이터 명령 (core/src/api.rs) */
export async function call(cmd, args = {}) {
  if (T) return T.core.invoke('api', { cmd, args });
  const r = await fetch('/api/' + cmd, { method: 'POST', body: JSON.stringify(args) });
  if (!r.ok) throw await r.text();
  return r.json();
}

const inBrowser = {
  sticky_open: async ({ id }) => {
    await call('sticky_update', { id, patch: { is_open: true } });
    window.open(`sticky.html?id=${id}`, `sticky-${id}`, 'width=260,height=220');
  },
};

/** 창 열기·닫기 등 EXE에서만 되는 명령 (app/src/main.rs) */
export async function win(cmd, args = {}) {
  return T ? T.core.invoke(cmd, args) : inBrowser[cmd]?.(args);
}

/** 이 창에 온 이벤트만 받는다. target을 안 정하면 다른 창에 보낸 것까지 받는다. */
export const on = (event, fn) => T?.event.listen(event, (e) => fn(e.payload), { target: T.webviewWindow.getCurrentWebviewWindow().label });

/** 종료 직전에 누른 키가 아직 화면에 들어오는 중일 수 있어 잠깐 기다린다. */
export const settle = () => new Promise((ok) => setTimeout(ok, 80));
/** 종료 요청: 마지막 입력까지 저장하고 알린다. */
export async function lastFlush(flush) {
  await settle();
  await flush();
  win('win_flushed');
}

/** 누른 키. 한/영 상태와 무관하게 자판 위치(e.code)로 보되, RPA·화면 키보드처럼 위치 정보가 없으면 키 번호로 알아낸다. */
const KEYS = { 107: 'NumpadAdd', 109: 'NumpadSubtract', 187: 'Equal', 189: 'Minus' };
export function codeOf(e) {
  if (e.code) return e.code;
  const n = e.keyCode;
  return n >= 65 && n <= 90 ? 'Key' + String.fromCharCode(n) : KEYS[n] ?? e.key;
}

/** 요소 만들기: h('button.link', { onclick }, '글자', 다른요소) */
export function h(spec, props = {}, ...children) {
  const [tag, ...cls] = spec.split('.');
  const el = document.createElement(tag || 'div');
  if (cls.length) el.className = cls.join(' ');
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k in el && typeof v !== 'string') el[k] = v;
    else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...children.flat().filter((c) => c != null && c !== false));
  return el;
}

export function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('class', 'i');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', '#i-' + name);
  svg.append(use);
  return svg;
}

export function toast(text, { action, run, error } = {}) {
  const box = document.getElementById('toasts');
  const el = h('div.toast' + (error ? '.error' : ''), {}, h('span', {}, text));
  const close = () => el.remove();
  if (action) el.append(h('button', { onclick: () => { close(); run(); } }, action));
  while (box.children.length > 2) box.firstChild.remove();
  box.append(el);
  setTimeout(close, action || error ? 7000 : 2600);
}

export const fail = (what) => (e) => { console.error(e); toast(`${what}: ${e?.message ?? e}`, { error: true }); };

/** 밝게 / 어둡게 / 시스템 */
const dark = matchMedia('(prefers-color-scheme: dark)');
let theme = 'dark';
export function setTheme(mode = theme) {
  theme = mode;
  const on = mode === 'dark' || (mode === 'system' && dark.matches);
  document.documentElement.dataset.theme = on ? 'dark' : 'light';
  win('win_theme', { mode, dark: on }).catch(() => {});
  dispatchEvent(new Event('themechange'));
}
dark.addEventListener('change', () => theme === 'system' && setTheme());
