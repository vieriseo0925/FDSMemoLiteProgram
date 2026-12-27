// 실제 EXE를 Windows에서 실행해 확인한다. (GitHub Actions의 windows 작업에서 돌린다)
//   node --test e2e/windows.test.js target/release/FDS-LITE-Memo.exe
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { spawn, execFileSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { chromium } = require('playwright');

const EXE = path.resolve(process.env.APP_EXE || path.join(__dirname, '../target/release/FDS-LITE-Memo.exe'));
const OUT = path.resolve(process.env.SHOTS || path.join(__dirname, '../target/shots'));
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fdsmemo-win-'));
const app = path.join(dir, 'app');
const db = path.join(dir, 'FDS LITE Memo', 'fds_memo.db');

const WIN32 = `
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  public static bool Top(IntPtr h) { return (GetWindowLong(h, -20) & 8) != 0; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  public struct R { public int L, T, Rt, B; }
  public static string Text(IntPtr h) { var s = new StringBuilder(200); GetWindowText(h, s, 200); return s.ToString(); }
  public static int Order(string t) { int i = 0, at = -1; EnumWindows((h, l) => { i++; if (at < 0 && IsWindowVisible(h) && Text(h) == t) at = i; return true; }, IntPtr.Zero); return at; }
  public static IntPtr[] Find(string t) { var r = new List<IntPtr>(); EnumWindows((h, l) => { if (IsWindowVisible(h) && Text(h) == t) r.Add(h); return true; }, IntPtr.Zero); return r.ToArray(); }
}
'@
$MAIN = 'FDS LITE 메모'; $NOTE = '포스트잇'
`;
const psFile = path.join(dir, 'step.ps1');
function ps(script) {
  fs.writeFileSync(psFile, '\ufeff' + WIN32 + script);
  return execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', psFile], { encoding: 'utf8' }).trim();
}
const shot = (name) => {
  fs.mkdirSync(OUT, { recursive: true });
  ps(`$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save('${path.join(OUT, name + '.png')}')`);
};
const py = (code, ...args) => execFileSync('python', ['-B', '-X', 'utf8', '-c', code, ...args], { encoding: 'utf8' });
const query = (sql) => JSON.parse(py('import sqlite3,sys,json; print(json.dumps(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchall()))', db, sql));

/** EXE를 실행하고 안의 화면(WebView2)에 연결한다. */
const PORT = 9333, POLICY = String.raw`HKCU:\Software\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments`;
async function start() {
  const proc = spawn(path.join(app, path.basename(EXE)), { env: { ...process.env, APPDATA: dir, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}` } });
  proc.done = new Promise((ok) => proc.on('exit', ok));
  const t0 = Date.now();
  let browser, error;
  while (!browser) {
    if (Date.now() - t0 > 30_000) {
      shot('실패');
      console.log(ps(`Get-CimInstance Win32_Process -Filter "name like '%webview2%' or name like 'FDS%'" | % { $_.CommandLine }; netstat -ano | Select-String ':${PORT}'`));
      throw new Error('화면에 연결하지 못했습니다', { cause: error });
    }
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`).catch((e) => { error = e; return sleep(200); });
  }
  const ctx = browser.contexts()[0];
  const page = async (part) => {
    for (let i = 0; i < 100; i++) { const p = ctx.pages().find((p) => p.url().includes(part)); if (p) return p; await sleep(100); }
    throw new Error(`${part} 화면이 없습니다: ${ctx.pages().map((p) => p.url())}`);
  };
  const main = await page('index.html').catch(() => page('localhost/'));
  await main.waitForFunction(() => document.querySelector('#page .editor'));
  return { proc, ctx, page, main, browser };
}
const exited = (proc, ms) => Promise.race([proc.done.then(() => true), sleep(ms).then(() => false)]);

test('EXE 하나로 실행된다', { timeout: 240_000 }, async (t) => {
  fs.mkdirSync(app);
  fs.copyFileSync(EXE, path.join(app, path.basename(EXE)));
  py(`import sys; sys.path.insert(0, sys.argv[1])
from database import LiteDatabase
d = LiteDatabase(sys.argv[2])
d.save_free_memo('첫 상담 메모\\n우체국 123456-12-654321\\n\\n══════ 2026-12-01 09:30:00 ══════\\n\\n이영희 대포통장 의심\\n국민은행 123456-04-998877 50만원')
n = d.create_sticky_note('#F8BBD0'); d.save_sticky_note(n, {'content': '옛 포스트잇', 'color': '#F8BBD0', 'pos_x': 300, 'pos_y': 300, 'width': 220, 'height': 160})
d.close()`, path.join(__dirname, '../../src'), path.join(app, 'data/lite_memo.db'));

  // 환경 변수가 통하지 않는 WebView2 버전도 있어 정책으로도 디버깅 포트를 연다.
  const exe = path.basename(EXE);
  ps(`[void](New-Item -Force -Path '${POLICY}'); Set-ItemProperty '${POLICY}' '${exe}' '--remote-debugging-port=${PORT}'`);
  t.after(() => ps(`Remove-ItemProperty '${POLICY}' '${exe}'`));

  let a = await start();
  await t.test('이전 파이썬 버전의 메모와 포스트잇을 가져온다', async () => {
    await a.main.waitForFunction(() => document.querySelectorAll('.item').length === 2);
    assert.deepEqual(query('select memo_date from memos where text like "이영희%"'), [['2026-12-01 09:30:00']]);
    assert.equal(await (await a.page('sticky.html')).locator('#text').inputValue(), '옛 포스트잇');
  });
  await t.test('창이 화면 밖으로 나가지 않고, 포스트잇이 메인 창 앞에 보인다', async () => {
    await sleep(500);
    const [win, area, front] = ps(`$r = New-Object W+R; [void][W]::GetWindowRect([W]::Find($MAIN)[0], [ref]$r); $a = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
      "$($r.L),$($r.T),$($r.Rt),$($r.B)"; "$($a.Left),$($a.Top),$($a.Right),$($a.Bottom)"; [W]::Order($NOTE) -lt [W]::Order($MAIN)`).split(/\r?\n/);
    const [l, top, r, b] = win.split(',').map(Number), [al, at, ar, ab] = area.split(',').map(Number);
    t.diagnostic(`창 ${win} / 화면 ${area}`);
    assert.ok(l >= al - 8 && top >= at && r <= ar + 8 && b <= ab + 8, `창 ${win}, 화면 ${area}`); // 8: Windows의 보이지 않는 테두리
    assert.equal(front, 'True');
  });
  await t.test('메인 창이 앞에 뜨고, 클릭하지 않아도 바로 입력된다', async () => {
    await sleep(500);
    assert.equal(ps('[W]::Text([W]::GetForegroundWindow())'), 'FDS LITE 메모');
    ps(`[Windows.Forms.SendKeys]::SendWait('%{ENTER}'); Start-Sleep -m 300; [Windows.Forms.SendKeys]::SendWait('native keys'); [Windows.Forms.SendKeys]::SendWait('{ENTER}')`);
    await a.main.keyboard.type('김민수 우체국 123456-12-111111 100만원');
    await a.main.waitForFunction(() => /^저장됨/.test(document.getElementById('saved').textContent));
    await a.main.waitForFunction(() => document.getElementById('facts').textContent.includes('123456-12-111111'));
    assert.deepEqual(query('select text from memos where id = 3'), [['native keys\n김민수 우체국 123456-12-111111 100만원']]);
    shot('1-메인');
  });
  await t.test('시각은 한국시간이다', async () => {
    const [[date]] = query('select memo_date from memos where id = 3');
    const kst = new Date(Date.now() + 9 * 3600e3).toISOString().slice(0, 16).replace('T', ' ');
    const label = await a.main.locator('#clock').textContent();
    t.diagnostic(`저장 ${date} / 실제 KST ${kst} / 표시 "${label}"`);
    assert.ok(Math.abs(new Date(date) - new Date(kst)) < 120_000, `${date} ≠ ${kst}`);
  });
  await t.test('강화된 검색이 동작한다', async () => {
    await a.main.keyboard.press('Control+f');
    await a.main.keyboard.type('ㄱㅁㅅ 100만');
    await a.main.waitForFunction(() => document.getElementById('count').textContent === '검색 결과 1건');
    await a.main.keyboard.press('Escape');
  });
  let id;
  await t.test('포스트잇을 만들면 그 창에 바로 쓸 수 있다', async () => {
    await a.main.click('#add-sticky');
    for (let i = 0; i < 50 && ps('[W]::Find($NOTE).Count') !== '2'; i++) await sleep(100);
    [[id]] = query('select max(id) from stickies');
    const s = await a.page(`sticky.html?id=${id}`);
    await s.waitForFunction(() => document.activeElement?.id === 'text');
    await sleep(300);
    ps(`[Windows.Forms.SendKeys]::SendWait('sticky keys')`);
    await s.waitForFunction(() => document.getElementById('text').value === 'sticky keys');
    shot('2-포스트잇');
  });
  await t.test('포스트잇 하나를 Alt+F4로 닫아도 나머지는 남고 내용이 저장된다', async () => {
    ps(`[Windows.Forms.SendKeys]::SendWait(' bye%{F4}'); Start-Sleep -m 1000`);
    assert.equal(ps('[W]::Find($NOTE).Count'), '1');
    assert.deepEqual(query(`select content, is_open from stickies where id = ${id}`), [['sticky keys bye', 0]]);
    assert.equal(a.proc.exitCode, null);
  });
  await t.test('항상 위를 켜면 메모장과 포스트잇이 함께 올라간다', async () => {
    const tops = () => ps('"$([W]::Top([W]::Find($MAIN)[0])) $([W]::Top([W]::Find($NOTE)[0]))"');
    assert.equal(tops(), 'False False');
    await a.main.click('#on-top');
    await sleep(300);
    assert.equal(tops(), 'True True');
    await a.main.click('#on-top');
    await sleep(300);
    assert.equal(tops(), 'False False');
  });
  await t.test('한 번 더 실행하면 새로 뜨지 않고 기존 창을 쓴다', async () => {
    const second = spawn(path.join(app, path.basename(EXE)), { env: { ...process.env, APPDATA: dir } });
    second.done = new Promise((ok) => second.on('exit', ok));
    assert.ok(await exited(second, 8000));
    assert.equal(ps('[W]::Find($MAIN).Count'), '1');
  });
  await t.test('쓰자마자 창을 닫아도 저장되고, 위치를 기억한다', async () => {
    ps(`$h = [W]::Find($NOTE)[0]; [void][W]::SetWindowPos($h, 0, 700, 420, 0, 0, 0x15); $h = [W]::Find($MAIN)[0]; [void][W]::SetWindowPos($h, 0, 40, 30, 980, 640, 0x14)`);
    await sleep(300);
    await a.main.click('#page .editor');
    await a.main.keyboard.press('Control+End');
    await a.main.keyboard.type(' 마지막');
    ps(`[void][W]::PostMessage([W]::Find($MAIN)[0], 0x10, 0, 0)`);
    assert.ok(await exited(a.proc, 5000), '종료되지 않았습니다');
    assert.match(query('select text from memos where id = 3')[0][0], / 마지막$/);
    assert.deepEqual(query('select x, y, w, h from stickies where id = 1'), [[700, 420, 220, 160]]);

    a = await start();
    assert.equal(ps('$r = New-Object W+R; [void][W]::GetWindowRect([W]::Find($MAIN)[0], [ref]$r); "$($r.L),$($r.T)"'), '40,30');
    for (let i = 0; i < 50 && ps('[W]::Find($NOTE).Count') !== '1'; i++) await sleep(100);
    assert.equal(ps('$r = New-Object W+R; [void][W]::GetWindowRect([W]::Find($NOTE)[0], [ref]$r); "$($r.L),$($r.T)"'), '700,420');
    shot('3-다시-실행');
    ps(`[void][W]::PostMessage([W]::Find($MAIN)[0], 0x10, 0, 0)`);
    assert.ok(await exited(a.proc, 5000));
  });
  await sleep(500);
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
});
