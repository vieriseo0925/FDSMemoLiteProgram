// 포스트잇 창 하나
import { call, win, on, codeOf, lastFlush, settle } from './api.js';
import { STICKY } from './dialogs.js';

const $ = (id) => document.getElementById(id);
const id = +new URLSearchParams(location.search).get('id');
const text = $('text');
let timer = 0, dirty = false, saving = Promise.resolve(), loaded = false;

const update = (patch) => call('sticky_update', { id, patch });
/** 밀린 내용을 저장한다. 실패하면 dirty로 남고 3초 뒤 다시 시도한다. */
function flush() {
  clearTimeout(timer);
  saving = saving.then(async () => {
    if (!dirty || !loaded) return;
    dirty = false;
    try {
      await update({ content: text.value });
      document.body.classList.remove('unsaved');
    } catch {
      dirty = true;
      document.body.classList.add('unsaved');
      clearTimeout(timer);
      timer = setTimeout(flush, 3000);
    }
  });
  return saving;
}
text.addEventListener('input', () => { dirty = true; clearTimeout(timer); timer = setTimeout(flush, 500); });
addEventListener('blur', flush);
const paint = (c) => document.documentElement.style.setProperty('--c', STICKY[c] ?? STICKY.yellow);

const s = await call('sticky', { id });
// 불러오는 사이에 쓴 글이 있으면 덮어쓰지 않고 뒤에 붙인다.
if (s.content) text.value = s.content + text.value;
loaded = true;
if (dirty) flush();
paint(s.color);
$('top').setAttribute('aria-pressed', String(s.on_top));
if (s.memo_id != null) {
  $('link').hidden = false;
  $('link').textContent = s.memo_title || '제목 없는 메모';
}
if (!s.content) text.focus();

$('link').onclick = () => win('win_open_memo', { id: s.memo_id });
$('top').onclick = async () => {
  s.on_top = !s.on_top;
  $('top').setAttribute('aria-pressed', String(s.on_top));
  await win('sticky_on_top', { id, onTop: s.on_top });
};
$('colors').onclick = () => {
  $('palette').hidden = !$('palette').hidden;
  $('colors').setAttribute('aria-expanded', String(!$('palette').hidden));
};
for (const [name, color] of Object.entries(STICKY)) {
  const b = document.createElement('button');
  b.style.background = color;
  b.title = { yellow: '노란색', sky: '하늘색', pink: '분홍색', green: '초록색', orange: '주황색', purple: '보라색', white: '흰색', red: '빨간색' }[name];
  b.onclick = () => { paint(name); update({ color: name }); $('colors').click(); text.focus(); };
  $('palette').append(b);
}
$('close').onclick = async () => { await settle(); await flush(); if (!dirty) await win('sticky_close', { id }); };
on('close', () => $('close').click()); // Alt+F4
document.addEventListener('keydown', (e) => {
  if (e.key === 'F5' || (e.ctrlKey && 'KeyR KeyP KeyF KeyJ KeyU'.split(' ').includes(codeOf(e)))) e.preventDefault();
});
document.addEventListener('contextmenu', (e) => e.target !== text && e.preventDefault());
on('flush', () => lastFlush(flush));
