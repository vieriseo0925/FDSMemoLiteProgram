// 설정·도움말·포스트잇 목록·날짜/색상 선택 창
import { call, win, h, icon, toast, fail } from './api.js';

export const FONTS = ['맑은 고딕', '나눔고딕', '굴림', '돋움', '바탕', 'Arial', 'Consolas', 'Courier New'];
export const SIZES = [10, 11, 12, 13, 14, 15, 16, 18, 20, 24];
export const STICKY = { yellow: '#fff3a3', sky: '#cdeafb', pink: '#fbd3e0', green: '#d3efd5', orange: '#ffe0b8', purple: '#e6d5f2', white: '#fafafa', red: '#ffd1d1' };
const COLORS = ['#e03131', '#e8590c', '#c98a00', '#2f9e44', '#0c8599', '#1c7ed6', '#7048e8', '#c2255c', '#a0522d', '#5c940d', '#495057', '#868e96'];

function dialog(title, body, foot) {
  const d = h('dialog', { 'aria-label': title },
    h('div.dlg-head', {}, h('h2', {}, title), h('button.icon', { title: '닫기 (Esc)', onclick: () => d.close() }, icon('x'))),
    h('div.dlg-body', {}, body), foot && h('div.dlg-foot', {}, foot));
  d.addEventListener('close', () => d.remove());
  d.addEventListener('mousedown', (e) => e.target === d && d.close());
  document.body.append(d);
  d.showModal();
  return d;
}

export function confirmDialog(title, text, yes) {
  return new Promise((done) => {
    let ok = false;
    const d = dialog(title, h('p', {}, text), [
      h('button.soft', { onclick: () => d.close() }, '취소'),
      h('button.primary.danger', { onclick: () => { ok = true; d.close(); } }, yes),
    ]);
    d.addEventListener('close', () => done(ok));
  });
}

const row = (label, note, control) => h('div.row', {}, h('div', {}, label, note && h('small', {}, note)), control);
const select = (value, options, change) => {
  const s = h('select', { onchange: () => change(s.value) }, options.map(([v, t]) => h('option', { value: v }, t)));
  s.value = value;
  return s;
};

export function settingsDialog({ boot, settings, clock, set, sync, imported }) {
  const clockText = (c) => (c.source === 'kst' ? `한국표준시 (${c.server})` : '표준시 서버에 연결할 수 없어 Windows 시간을 사용 중입니다.');
  const time = h('small', {}, clockText(clock));
  dialog('설정', [
    row('테마', null, select(settings.theme ?? 'dark', [['dark', '어둡게'], ['light', '밝게'], ['system', 'Windows 설정 따름']], (v) => set('theme', v))),
    row('글꼴', null, select(settings.font_family ?? FONTS[0], FONTS.map((f) => [f, f]), (v) => set('font_family', v))),
    row('글자 크기', null, select(settings.font_size ?? '12', SIZES.map((n) => [String(n), n + 'pt']), (v) => set('font_size', v))),
    row('자동 저장', '입력을 멈춘 뒤 저장하기까지의 시간', select(settings.autosave_ms ?? '700', [['300', '바로'], ['700', '0.7초'], ['2000', '2초'], ['5000', '5초']], (v) => set('autosave_ms', v))),
    h('div.row', {}, h('div', {}, '메모 날짜에 쓰는 시각', time), h('button.soft', { onclick: async () => { time.textContent = '동기화하는 중…'; time.textContent = clockText(await sync()); } }, '다시 동기화')),
    row('저장 위치', boot.data_path, h('button.soft', { onclick: () => win('win_open_folder').catch(fail('폴더를 열지 못했습니다')) }, '폴더 열기')),
    row('이전 버전 메모 가져오기', '파이썬 버전의 data\\lite_memo.db 파일을 고르세요. 원본은 바뀌지 않습니다.', h('button.soft', { onclick: async () => {
      try {
        const path = await win('win_pick_legacy');
        if (!path) return;
        const r = await call('import_legacy', { path });
        await imported();
        toast(`메모 ${r.memos}건, 포스트잇 ${r.stickies}개를 가져왔습니다.` + (r.skipped ? ` (이미 있는 ${r.skipped}건은 건너뜀)` : ''));
      } catch (e) { fail('가져오지 못했습니다')(e); }
    } }, '파일 선택')),
    row('도움말', `FDS LITE 메모 ${boot.version}`, h('button.soft', { onclick: helpDialog }, '검색·단축키 보기')),
  ]);
}

export function helpDialog() {
  const table = (rows) => h('table.help', {}, h('tbody', {}, rows.map(([a, b]) => h('tr', {}, h('td', {}, h('code', {}, a)), h('td', {}, b)))));
  dialog('도움말', [
    h('h3', {}, '검색'),
    table([
      ['김민수 이체', '두 단어가 모두 있는 메모'],
      ['신한|국민', '둘 중 하나라도 있는 메모'],
      ['이체 -취소', '‘취소’가 있는 메모는 제외'],
      ['"피해 접수"', '띄어쓰기까지 똑같은 구문'],
      ['ㅂㅇㅅㅍㅅ', '초성으로 찾기 (김ㅁㅅ처럼 섞어도 됩니다)'],
      ['12345604', '하이픈·쉼표를 무시하고 번호 찾기'],
      ['100만', '1,000,000원으로 적힌 금액도 함께 찾기'],
      ['카뱅', '카카오뱅크도 함께 찾기 (은행·업무 약어)'],
    ]),
    h('h3', {}, '조건을 붙여 찾기'),
    table([
      ['계좌:1234  우체국:1234  상대:신한', '계좌번호나 은행명으로'],
      ['고객:9876  제목:상담', '고객번호, 제목에서만'],
      ['날짜:오늘  날짜:지난주  날짜:7일', '메모 날짜로 (작성: 은 처음 쓴 날짜만)'],
      ['날짜:2026-12-01~2026-12-15', '기간으로 (2026-12, ~2026-11 도 됩니다)'],
      ['금액:>=100만  금액:100만~500만', '금액 범위로'],
    ]),
    h('h3', {}, '단축키'),
    table([
      ['Alt+Enter, Ctrl+N', '새 메모'],
      ['Alt+Shift+Enter', '커서 뒤의 내용을 새 메모로 나누기'],
      ['Alt+↑, Alt+↓', '이전·다음 메모'],
      ['Ctrl+F', '검색 (↑↓로 미리 보고 Enter로 열기, Esc로 지우기)'],
      ['F3, Shift+F3', '메모 안에서 다음·이전 검색 결과'],
      ['Ctrl+B, Ctrl+I, Ctrl+U', '굵게, 기울임, 밑줄'],
      ['Ctrl+휠', '글자 크기'],
      ['Ctrl+S', '바로 저장'],
    ]),
    h('h3', {}, '입력 도움'),
    table([
      ['국민 + Space', '국민은행으로 바꿉니다. 바로 Backspace를 누르면 되돌립니다.'],
      ['신한 110123456789 + Space', '은행명 뒤의 숫자를 110-123-456789로 바꿉니다.'],
      ['1500000원 + Space', '1,500,000원 (150만원)으로 바꿉니다.'],
      ['[[메모 제목]]', '다른 메모로 가는 링크를 만듭니다. 그래프에서 연결을 볼 수 있습니다.'],
    ]),
  ]);
}

export async function stickyDialog({ memoId, open, onChange }) {
  const box = h('div', {});
  const find = h('input.find', { type: 'search', placeholder: '포스트잇 내용 검색', 'aria-label': '포스트잇 내용 검색', oninput: () => draw() });
  const draw = async () => {
    const word = find.value.trim().toLowerCase();
    const list = (await call('stickies')).filter((s) => (memoId == null || s.memo_id === memoId) && s.content.toLowerCase().includes(word));
    box.replaceChildren(...list.map((s) => {
      const el = h('div.st', {},
        h('button', { title: '포스트잇 열기', onclick: () => win('sticky_open', { id: s.id }) },
          h('p', {}, s.content.trim() || '(빈 포스트잇)'), h('small', {}, s.updated_at.slice(0, 16), s.on_top && ' · 항상 위')),
        s.memo_id != null && h('button.icon', { title: `연결된 메모 열기: ${s.memo_title || '제목 없음'}`, onclick: () => { d.close(); open(s.memo_id, { scroll: true }); } }, icon('read')),
        h('button.icon', { title: '포스트잇 삭제', onclick: async () => {
          if (s.content.trim() && !await confirmDialog('이 포스트잇을 삭제할까요?', s.content.trim().slice(0, 80), '삭제')) return;
          await win('sticky_close', { id: s.id });
          await call('sticky_delete', { id: s.id });
          onChange();
          draw();
        } }, icon('trash')));
      el.style.setProperty('--c', STICKY[s.color] ?? STICKY.yellow);
      return el;
    }));
    if (!list.length) box.append(h('div.empty', {}, word ? '찾는 내용이 있는 포스트잇이 없습니다.' : '포스트잇이 없습니다.'));
  };
  const add = h('button.primary', { onclick: async () => {
    const s = await call('sticky_create', { memo_id: memoId ?? null });
    await win('sticky_open', { id: s.id });
    onChange();
    draw();
  } }, memoId == null ? '새 포스트잇' : '이 메모에 붙이기');
  const d = dialog(memoId == null ? '포스트잇' : '이 메모의 포스트잇', [memoId == null && find, box], add);
  await draw();
}

// ── 버튼 아래에 뜨는 작은 창 ──
function popover(anchor, el) {
  document.querySelector('.popover')?.close();
  const r = anchor.getBoundingClientRect();
  document.body.append(el);
  el.style.left = Math.min(r.left, innerWidth - el.offsetWidth - 12) + 'px';
  el.style.top = r.bottom + 6 + 'px';
  const out = (e) => !el.contains(e.target) && el.close();
  const key = (e) => { if (e.key === 'Escape') { e.stopPropagation(); el.close(); anchor.focus(); } };
  el.close = () => { el.remove(); document.removeEventListener('mousedown', out, true); document.removeEventListener('keydown', key, true); };
  document.addEventListener('mousedown', out, true);
  document.addEventListener('keydown', key, true);
  return el;
}

export function datePopover(anchor, memo, today, set) {
  const day = h('input', { type: 'date', value: memo.memo_date.slice(0, 10), 'aria-label': '고정할 날짜' });
  const auto = h('input', { type: 'radio', name: 'mode', checked: !memo.date_fixed });
  const fixed = h('input', { type: 'radio', name: 'mode', checked: memo.date_fixed });
  auto.onchange = () => set(null).catch(fail('날짜를 바꾸지 못했습니다'));
  const fix = () => { fixed.checked = true; set(day.value || today).catch(fail('날짜를 바꾸지 못했습니다')); };
  fixed.onchange = day.onchange = fix;
  popover(anchor, h('div.popover.date-pop', {},
    h('label', {}, auto, '자동', h('small', {}, '내용을 고쳐 저장할 때마다 그 시각으로 바뀝니다.')),
    h('label', {}, fixed, '날짜 고정', day),
    h('small.muted', {}, `처음 작성한 시각 ${memo.created_at.slice(0, 16)}`)));
}

export function colorPopover(anchor, pick) {
  const choose = (c) => { p.close(); pick(c); };
  const custom = h('input', { type: 'color', onchange: () => choose(custom.value) });
  const p = popover(anchor, h('div.popover.palette', { onmousedown: (e) => e.target !== custom && e.preventDefault() },
    COLORS.map((c) => { const b = h('button', { title: c, onclick: () => choose(c) }); b.style.background = c; return b; }),
    h('button.wide', { onclick: () => choose(null) }, '기본색'),
    h('label.wide', {}, '직접 선택', custom)));
}
