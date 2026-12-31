// 화면 테스트. 실제 Rust 백엔드(devserver)에 연결된 화면을 Chromium으로 조작한다.
//   cargo build --example devserver && node --test e2e/ui.test.js
const { describe, test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { mkdtempSync, rmSync } = require('node:fs');
const { tmpdir } = require('node:os');
const path = require('node:path');
const { chromium } = require('playwright');

const BIN = path.join(__dirname, `../target/${process.env.E2E_PROFILE || 'debug'}/examples/devserver` + (process.platform === 'win32' ? '.exe' : ''));
let browser;
before(async () => { browser = await chromium.launch({ channel: process.env.E2E_CHANNEL }); });
after(() => browser.close());

const cases = [];
/** 빈 DB로 서버와 화면을 띄워 fn을 실행한다. */
function ui(name, fn) {
  cases.push([name, async () => {
    const dir = mkdtempSync(path.join(tmpdir(), 'fdsmemo-e2e-'));
    const srv = spawn(BIN, [path.join(dir, 'memo.db'), '0'], { env: { ...process.env, TZ: 'Asia/Seoul' } });
    const ctx = await browser.newContext({ viewport: { width: 1280, height: 820 }, timezoneId: 'Asia/Seoul', permissions: ['clipboard-read', 'clipboard-write'] });
    const p = await ctx.newPage(), errors = [];
    p.setDefaultTimeout(5000);
    p.on('pageerror', (e) => errors.push(e.message));
    p.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
    try {
      const url = String(await new Promise((ok) => srv.stdout.once('data', ok))).trim();
      p.errors = errors;
      p.api = (cmd, args = {}) => p.evaluate(([c, a]) => fetch('/api/' + c, { method: 'POST', body: JSON.stringify(a) }).then((r) => r.json()), [cmd, args]);
      p.put = (text) => p.api('save', { id: null, text, html: text.split('\n').map((l) => `<div>${l || '<br>'}</div>`).join('') });
      p.go = async () => { await p.goto(url); await p.waitForFunction(() => document.activeElement?.classList.contains('editor')); };
      p.saved = () => p.waitForFunction(() => /^저장됨/.test(document.getElementById('saved').textContent));
      p.text = () => p.evaluate(async () => (await import('/js/doc.js')).flatten(document.querySelector('#page .editor')).text);
      p.type = (t) => p.keyboard.type(t);
      const cdp = await ctx.newCDPSession(p);
      // 한글 입력기 흉내: 조합 단계마다 갱신하고 마지막에 확정한다.
      p.compose = async (...steps) => { for (const t of steps) await cdp.send('Input.imeSetComposition', { text: t, selectionStart: t.length, selectionEnd: t.length }); };
      p.commit = (t) => cdp.send('Input.insertText', { text: t });
      await p.go();
      await fn(p);
      assert.deepEqual(errors, []);
    } finally {
      await ctx.close();
      // Windows에서는 서버가 완전히 끝나야 DB 파일을 지울 수 있다.
      await new Promise((ok) => { srv.on('exit', ok); srv.kill(); });
      rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
    }
  }]);
}
const items = (p) => p.locator('.item .t').allTextContents();
const press = async (p, ...keys) => { for (const k of keys) await p.keyboard.press(k); };

ui('입력하면 저절로 저장되고 다시 열어도 남아 있다', async (p) => {
  await p.type('첫 메모');
  await press(p, 'Enter');
  await p.type('둘째 줄');
  await p.saved();
  await p.go();
  assert.equal(await p.text(), '첫 메모\n둘째 줄');
  assert.deepEqual(await items(p), ['첫 메모']);
});

ui('다른 메모로 옮기거나 새 메모를 만들어도 방금 쓴 내용이 남는다', async (p) => {
  await p.type('하나');
  await press(p, 'Alt+Enter');
  await p.type('둘');
  await press(p, 'Alt+Enter');
  await p.type('셋');
  await press(p, 'Alt+ArrowDown'); // 저장을 기다리지 않고 바로 이동
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '둘');
  const rows = await p.api('list');
  assert.deepEqual(rows.map((r) => r.title), ['셋', '둘', '하나']);
});

ui('고치면 날짜가 오늘로 바뀌고, 고정하면 그대로다', async (p) => {
  const { id } = await p.put('옛 메모');
  await p.api('set_date', { id, date: '2020-01-02' });
  await p.go();
  await p.type(' 수정');
  await p.saved();
  assert.match(await p.locator('#date').textContent(), /2020-01-02.*고정/);
  await p.click('#date');
  await p.getByRole('radio', { name: /자동/ }).click();
  await press(p, 'Escape');
  await p.click('#page .editor');
  await p.type('!');
  await p.saved();
  const today = new Date().toLocaleDateString('sv-SE', { timeZone: 'Asia/Seoul' });
  await p.waitForFunction((d) => document.querySelector('#date b').textContent.startsWith(d), today);
  assert.equal(await p.locator('.group').first().textContent(), '오늘');
});

ui('한글 조합이 끊기지 않고 저장·강조와 함께 동작한다', async (p) => {
  await p.compose('ㅅ', '사', '삭');
  await p.compose('사기'); await p.commit('사기');
  await p.compose('ㅍ', '피', '핗');
  await p.waitForTimeout(1100); // 조합 중에 자동 저장·분석이 일어나게 둔다
  await p.compose('피해'); await p.commit('피해');
  await p.saved();
  assert.equal(await p.text(), '사기피해');
  await p.waitForFunction(() => CSS.highlights.has('kw-red'));
  assert.equal((await p.api('list'))[0].title, '사기피해');
});

ui('약어 + Space는 변환되고 Backspace로 되돌린다', async (p) => {
  await p.compose('국', '국미', '국민'); await p.commit('국민');
  await p.locator('#popup').waitFor();
  await press(p, 'Space');
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '국민은행 ');
  await press(p, 'Backspace');
  assert.equal(await p.text(), '국민 ');
  await p.type('연금 ');
  await p.waitForTimeout(50);
  assert.equal(await p.text(), '국민 연금 ');
});

ui('조합 중에 누른 Tab도 한 번만 적용된다', async (p) => {
  await p.compose('카', '캅', '카배', '카뱅');
  await p.locator('#popup').waitFor();
  // Windows 한글 입력기의 순서: Tab(229) → 조합 확정 → Tab
  await p.evaluate(() => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { code: 'Tab', key: 'Process', keyCode: 229, isComposing: true, bubbles: true, cancelable: true })));
  await p.commit('카뱅');
  await press(p, 'Tab');
  await p.waitForTimeout(80);
  assert.equal(await p.text(), '카카오뱅크');
});

ui('방향키로 고른 약어를 Enter로 넣고, 안 골랐으면 줄을 바꾼다', async (p) => {
  await p.type('카');
  await p.locator('#popup').waitFor();
  await press(p, 'Enter');
  await p.type('피신');
  await press(p, 'ArrowDown', 'Enter');
  assert.equal(await p.text(), '카\n피해신고 접수');
});

ui('자동완성을 끄거나 Esc를 누르면 바꾸지 않는다', async (p) => {
  await p.type('신한');
  await press(p, 'Escape', 'Space');
  await p.click('#auto');
  await p.type('농협 ');
  await p.waitForTimeout(50);
  assert.equal(await p.text(), '신한 농협 ');
});

ui('금액에 쉼표와 단위를, 은행명 뒤 계좌에 하이픈을 넣고 다른 숫자는 둔다', async (p) => {
  for (const [typed, want] of [
    ['1500000원', '1,500,000원 (150만원)'], ['150000000원', '150,000,000원 (1억 5,000만원)'], ['1234567원', '1,234,567원 (123만 4,567원)'], ['5000원', '5,000원'],
    ['50000', '50000'], ['2026', '2026'], ['987654321', '987654321'],
    ['신한은행 110123456789', '신한은행 110-123-456789'], ['우체국: 12345612654321', '우체국: 123456-12-654321'], ['김민수 110123456789', '김민수 110123456789'],
  ]) {
    await press(p, 'Control+a', 'Delete');
    await p.type(typed + ' ');
    await p.waitForTimeout(30);
    assert.equal(await p.text(), want + ' ');
  }
  await press(p, 'Control+a', 'Delete');
  await p.type('70000원 ');
  await p.waitForTimeout(30);
  await press(p, 'Control+z');
  assert.equal(await p.text(), '70000원 ');
});

ui('실행 취소가 다른 메모의 내용을 끌어오지 않는다', async (p) => {
  await p.type('첫째 메모 내용');
  await press(p, 'Alt+Enter');
  await p.type('둘째');
  await press(p, 'Alt+ArrowDown');
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent.startsWith('첫째'));
  await p.click('#page .editor');
  await press(p, 'Control+z', 'Control+z', 'Control+z');
  await p.waitForTimeout(900);
  assert.deepEqual((await p.api('list')).map((r) => r.title).sort(), ['둘째', '첫째 메모 내용']);
});

ui('서식은 저장되고 붙여넣기는 글자만 남긴다', async (p) => {
  await p.type('굵은 글자');
  await press(p, 'Control+a');
  await p.click('[data-cmd=bold]');
  await p.click('#color');
  await p.click('.palette button[title="#1c7ed6"]');
  await press(p, 'End', 'Enter');
  await p.evaluate(() => {
    const d = new DataTransfer();
    d.setData('text/plain', '가\r\n<b>나</b>\r\n\r\n다');
    d.setData('text/html', '<b onclick=alert(1)>x</b>');
    document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
  });
  assert.equal(await p.text(), '굵은 글자\n가\n<b>나</b>\n\n다');
  await p.type('라');
  await p.saved();
  const { id } = (await p.api('list'))[0];
  const m = await p.api('get', { id });
  assert.equal(m.text, '굵은 글자\n가\n<b>나</b>\n\n다라');
  assert.match(m.html, /^<div><b><font color="#1c7ed6">굵은 글자<\/font><\/b><\/div>/);
  assert.ok(m.html.includes('&lt;b&gt;나'));
  await p.go();
  assert.equal(await p.text(), m.text);
  assert.equal(await p.evaluate(async () => (await import('/js/doc.js')).serialize(document.querySelector('#page .editor'))), m.html);
});

ui('긴 글을 붙여넣어도 금방 끝난다', async (p) => {
  const ms = await p.evaluate(() => {
    const d = new DataTransfer(), t = performance.now();
    d.setData('text/plain', Array.from({ length: 3000 }, (_, i) => `${i} 국민은행 123456-04-123456 사기피해`).join('\n'));
    document.activeElement.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true }));
    return performance.now() - t;
  });
  assert.ok(ms < 3000, `${ms}ms`);
  await p.saved();
  assert.equal((await p.text()).split('\n').length, 3000);
});

ui('저장된 HTML에 스크립트가 있어도 실행되지 않는다', async (p) => {
  await p.api('save', { id: null, text: 'x', html: '<div>안녕<img src=x onerror="window.bad=1"><script>window.bad=1</script><a href="javascript:1">링크</a></div>' });
  await p.go();
  await p.waitForTimeout(100);
  assert.equal(await p.evaluate(() => window.bad), undefined);
  assert.equal(await p.locator('#page .editor img, #page .editor script, #page .editor a').count(), 0);
});

ui('검색: 입력 즉시 찾고 ↑↓로 보며 Enter로 들어간다', async (p) => {
  await p.put('김민수 보이스피싱\n우체국 123456-12-654321');
  await p.put('박지훈 상담\n김민수 언급');
  await p.put('관계없는 메모');
  await p.go();
  await press(p, 'Control+f');
  await p.type('김민수');
  await p.waitForFunction(() => document.getElementById('count').textContent === '검색 결과 2건');
  assert.deepEqual(await items(p), ['김민수 보이스피싱', '박지훈 상담']);
  assert.equal(await p.locator('.item mark').count(), 2);
  await press(p, 'ArrowDown', 'ArrowDown');
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent.startsWith('박지훈'));
  await p.waitForFunction(() => document.getElementById('find-count').textContent === '1 / 1');
  await press(p, 'Enter');
  await p.waitForFunction(() => document.activeElement.classList.contains('editor'));
  await press(p, 'Escape');
  await p.waitForFunction(() => document.getElementById('count').textContent === '메모 3건');
});

ui('검색: 한글 조합 중에도 결과가 나온다', async (p) => {
  await p.put('보이스피싱 접수');
  await p.go();
  await p.click('#q');
  await p.compose('ㅂ', '보', '봉', '보이', '보잇');
  await p.waitForFunction(() => document.getElementById('count').textContent === '검색 결과 1건');
  assert.match(await p.locator('.notice').textContent(), /비슷한 결과/);
});

ui('상세 검색과 기간 버튼', async (p) => {
  await p.put('가\n우체국 123456-12-654321 300만원');
  const { id } = await p.put('나\n신한 110-222-333444 10만원');
  await p.api('set_date', { id, date: '2020-05-05' });
  await p.go();
  await p.click('#q-more');
  const count = (n) => p.waitForFunction((t) => document.getElementById('count').textContent === t, n);
  await p.fill('[name=상대]', '110-222');
  await count('검색 결과 1건');
  assert.deepEqual(await items(p), ['나']);
  await p.click('#filters [type=reset]');
  await count('메모 2건');
  await p.fill('[name=min]', '100만');
  await count('검색 결과 1건');
  assert.deepEqual(await items(p), ['가']);
  await p.click('#filters [type=reset]');
  await p.fill('[name=from]', '2020-05-01');
  await p.fill('[name=to]', '2020-05-31');
  await count('검색 결과 1건');
  assert.deepEqual(await items(p), ['나']);
});

ui('같은 계좌가 나온 메모를 찾고 복사한다', async (p) => {
  await p.put('가\n국민 123456-04-123456');
  await p.put('나\nKB 12345604123456');
  await p.go();
  await p.locator('#facts').getByRole('button', { name: /국민은행/ }).click();
  assert.equal(await p.evaluate(() => navigator.clipboard.readText()), '12345604123456');
  await p.getByRole('button', { name: '다른 메모 1건' }).click();
  await p.waitForFunction(() => document.getElementById('count').textContent === '검색 결과 2건');
});

ui('[[링크]]: 자동 닫기, 제목 제안, 눌러서 이동', async (p) => {
  await p.put('이서준 대포통장');
  await p.go();
  await press(p, 'Alt+Enter');
  await p.type('관련 [[이서');
  await p.locator('#popup').waitFor();
  await press(p, 'Tab');
  assert.equal(await p.text(), '관련 [[이서준 대포통장]]');
  await p.type(' 참고');
  assert.equal(await p.text(), '관련 [[이서준 대포통장]] 참고');
  await p.waitForFunction(() => CSS.highlights.has('link'));
  const box = await p.evaluate(() => { const r = [...CSS.highlights.get('link')][0].getBoundingClientRect(); return [r.left + 40, r.top + 8]; });
  await p.mouse.click(...box);
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '이서준 대포통장');
  await p.waitForFunction(() => document.getElementById('facts').textContent.includes('이 메모를 링크'));
});

ui('커서 뒤를 새 메모로 나눈다', async (p) => {
  await p.type('앞 내용');
  await press(p, 'Enter');
  await p.type('뒤 내용');
  await press(p, 'Home', 'Alt+Shift+Enter');
  await p.waitForFunction(() => document.querySelectorAll('.item').length === 2);
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '뒤 내용');
  assert.deepEqual((await p.api('list')).map((r) => r.title).sort(), ['뒤 내용', '앞 내용']);
});

ui('삭제는 되돌릴 수 있고, 휴지통에서 복원된다', async (p) => {
  await p.put('남길 메모');
  await p.put('지울 메모');
  await p.go();
  await p.click('#del');
  await p.waitForFunction(() => document.querySelectorAll('.item').length === 1);
  await p.getByRole('button', { name: '실행 취소' }).click();
  await p.waitForFunction(() => document.querySelectorAll('.item').length === 2);
  await p.click('#del');
  await p.waitForFunction(() => document.querySelectorAll('.item').length === 1);
  await p.click('#nav-trash');
  await p.waitForFunction(() => document.getElementById('count').textContent === '휴지통 1건');
  assert.equal(await p.locator('#page .editor').getAttribute('contenteditable'), 'false');
  await p.click('#restore');
  await p.waitForFunction(() => document.getElementById('count').textContent === '메모 2건');
});

ui('이어보기·그래프·설정·도움말이 열린다', async (p) => {
  await p.put('기준 문서');
  await p.put('관련 메모\n[[기준 문서]] 사기의심');
  await p.go();
  await p.click('#read');
  await p.waitForFunction(() => document.querySelectorAll('.card').length === 2 && CSS.highlights.has('kw-orange'));
  await p.locator('.card').nth(1).click();
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '기준 문서');
  await p.click('#nav-graph');
  await p.locator('#graph-view canvas').waitFor();
  assert.ok(await p.locator('.graph-empty').isHidden());
  await p.click('#nav-graph');
  await p.click('#nav-settings');
  assert.equal(await p.evaluate(() => document.documentElement.dataset.theme), 'dark');
  await p.locator('dialog select').first().selectOption('light');
  assert.equal(await p.evaluate(() => document.documentElement.dataset.theme), 'light');
  await press(p, 'Escape', 'F1');
  assert.match(await p.locator('dialog').textContent(), /초성으로 찾기/);
  await press(p, 'Escape');
  await p.go();
  assert.equal(await p.evaluate(() => document.documentElement.dataset.theme), 'light');
});

ui('포스트잇: 만들고, 쓰고, 색을 바꾸면 저장된다', async (p) => {
  await p.type('붙일 메모');
  await p.saved();
  const popup = p.waitForEvent('popup');
  await p.click('#add-sticky');
  const s = await popup;
  await s.locator('#text').fill('회신 대기');
  assert.equal(await s.locator('#link').textContent(), '붙일 메모');
  await s.click('#colors');
  await s.click('#palette button[title=분홍색]');
  await s.waitForTimeout(700);
  const [st] = await p.api('stickies');
  assert.deepEqual([st.content, st.color, st.memo_title], ['회신 대기', 'pink', '붙일 메모']);
});

ui('포스트잇: 불러오는 중에 쓴 글을 덮어쓰지 않고, 저장에 실패하면 닫지 않는다', async (p) => {
  const { id } = await p.api('sticky_create');
  await p.api('sticky_update', { id, patch: { content: '먼저 있던 글 ' } });
  let release;
  const gate = new Promise((ok) => { release = ok; });
  await p.route('**/api/sticky', async (r) => { await gate; await r.continue(); });
  await p.goto(new URL(`/sticky.html?id=${id}`, p.url()).href);
  await p.locator('#text').pressSequentially('빨리 쓴 글');
  release();
  await p.waitForFunction(() => document.getElementById('text').value === '먼저 있던 글 빨리 쓴 글');
  const saved = async (want) => { for (let i = 0; i < 40 && (await p.api('stickies'))[0].content !== want; i++) await p.waitForTimeout(50); assert.equal((await p.api('stickies'))[0].content, want); };
  await saved('먼저 있던 글 빨리 쓴 글');

  let broken = true;
  await p.route('**/api/sticky_update', (r) => (broken ? r.fulfill({ status: 503, body: 'busy' }) : r.continue()));
  await p.locator('#text').fill('실패해도 남는 글');
  await p.waitForSelector('body.unsaved');
  assert.equal(await p.locator('#text').inputValue(), '실패해도 남는 글');
  broken = false;
  await p.click('#close');
  await saved('실패해도 남는 글');
  p.errors.length = 0; // 일부러 낸 503
});

ui('자판 위치 정보가 없는 키(RPA, 화면 키보드)로도 단축키와 제안이 동작한다', async (p) => {
  const cdp = await p.context().newCDPSession(p);
  const key = async (key, vk, modifiers = 0) => {
    for (const type of ['rawKeyDown', 'keyUp']) await cdp.send('Input.dispatchKeyEvent', { type, key, code: '', windowsVirtualKeyCode: vk, modifiers });
  };
  await p.type('첫 메모');
  await key('Enter', 13, 1); // Alt+Enter
  await p.type('신한');
  await key('Tab', 9);
  assert.equal(await p.text(), '신한은행');
  await key('ArrowDown', 40, 1); // Alt+↓
  await p.waitForFunction(() => document.querySelector('#page .editor').textContent === '첫 메모');
  await key('ㄹ', 70, 2); // 한글 상태의 Ctrl+F
  await p.waitForFunction(() => document.activeElement.id === 'q');
});

ui('항상 위 설정과 포스트잇 목록 검색', async (p) => {
  await p.click('#on-top');
  await p.waitForSelector('#on-top[aria-pressed=true]');
  await p.go();
  assert.equal(await p.getAttribute('#on-top', 'aria-pressed'), 'true');
  for (const content of ['회신 대기', 'ARS 점검']) { const { id } = await p.api('sticky_create'); await p.api('sticky_update', { id, patch: { content } }); }
  await p.click('#nav-sticky');
  await p.waitForFunction(() => document.querySelectorAll('.st').length === 2);
  await p.locator('.find').fill('ars');
  await p.waitForFunction(() => document.querySelectorAll('.st').length === 1);
  assert.match(await p.locator('.st').textContent(), /ARS 점검/);
  await p.locator('.find').fill('없는 말');
  await p.locator('.empty', { hasText: '찾는 내용이 있는' }).waitFor();
});

ui('첫 저장을 기다리지 않고 바로 고정하거나 포스트잇을 붙일 수 있다', async (p) => {
  assert.equal(await p.locator('#pin').isDisabled(), true);
  await p.type('방금 쓴 메모');
  await p.click('#pin', { timeout: 300 });
  await p.waitForSelector('#pin[aria-pressed=true]');
  await press(p, 'Alt+Enter');
  await p.type('또 하나');
  const popup = p.waitForEvent('popup');
  await p.click('#add-sticky', { timeout: 300 });
  await (await popup).waitForFunction(() => document.getElementById('link').textContent === '또 하나');
});

describe('화면', { concurrency: 4, timeout: 60_000 }, () => { for (const [name, fn] of cases) test(name, { timeout: 25_000 }, fn); });
