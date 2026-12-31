// 배포하는 EXE를 Windows에서 그대로 실행해 확인한다. (GitHub Actions의 windows 작업에서 돌린다)
// 사람처럼 실제 키보드·마우스 입력으로 조작하고, 결과는 저장된 DB와 창 상태로 본다.
//   node --test e2e/windows.test.js      (시험하는 동안 키보드와 마우스를 건드리지 말 것)
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { spawn, execFileSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const EXE = path.resolve(process.env.APP_EXE || path.join(__dirname, '../target/release/FDS-LITE-Memo.exe'));
const OUT = path.resolve(process.env.SHOTS || path.join(__dirname, '../target/shots'));
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'fdsmemo-win-'));
const app = path.join(dir, 'app');
const data = path.join(dir, 'FDS LITE Memo');

const CSHARP = `
using System; using System.Text; using System.Threading; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint n, IN[] i, int size);
  struct R { public int L, T, Rt, B; }
  [StructLayout(LayoutKind.Sequential)] struct KI { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit, Size = 40)] struct IN { [FieldOffset(0)] public uint type; [FieldOffset(8)] public KI ki; }
  static string Name(IntPtr h) { var s = new StringBuilder(200); GetWindowText(h, s, 200); return s.ToString(); }
  static List<IntPtr> All(string t) { var r = new List<IntPtr>(); EnumWindows((h, l) => { if (IsWindowVisible(h) && Name(h) == t) r.Add(h); return true; }, IntPtr.Zero); return r; }
  public static int Count(string t) { return All(t).Count; }
  public static IntPtr One(string t) { var a = All(t); return a.Count > 0 ? a[0] : IntPtr.Zero; }
  public static string Front() { return Name(GetForegroundWindow()); }
  public static bool Top(string t) { return (GetWindowLong(One(t), -20) & 8) != 0; }
  public static int Order(string t) { int i = 0, at = -1; EnumWindows((h, l) => { i++; if (at < 0 && IsWindowVisible(h) && Name(h) == t) at = i; return true; }, IntPtr.Zero); return at; }
  public static string Rect(string t) { R r; GetWindowRect(One(t), out r); return r.L + "," + r.T + "," + r.Rt + "," + r.B; }
  public static void Move(string t, int x, int y, int w, int h) { SetWindowPos(One(t), IntPtr.Zero, x, y, w, h, w == 0 ? 0x15u : 0x14u); }
  public static void Close(string t) { PostMessage(One(t), 0x10, IntPtr.Zero, IntPtr.Zero); }
  public static void Click(int x, int y) { SetCursorPos(x, y); Thread.Sleep(80); mouse_event(2, 0, 0, 0, IntPtr.Zero); Thread.Sleep(30); mouse_event(4, 0, 0, 0, IntPtr.Zero); Thread.Sleep(250); }
  [DllImport("user32.dll")] static extern uint MapVirtualKey(uint c, uint t);
  static void Send(ushort vk, bool up) {
    var i = new IN[1]; i[0].type = 1; i[0].ki.vk = vk; i[0].ki.scan = (ushort)MapVirtualKey(vk, 0);
    i[0].ki.flags = (up ? 2u : 0u) | (vk >= 33 && vk <= 46 ? 1u : 0u); // 방향키 등은 확장 키
    if (SendInput(1, i, 40) != 1) throw new Exception("SendInput " + Marshal.GetLastWin32Error());
    Thread.Sleep(15);
  }
  /** 실제 키보드처럼 누른다: Press(18, 13) = Alt+Enter */
  public static void Press(params int[] vks) {
    foreach (int v in vks) Send((ushort)v, false);
    Array.Reverse(vks);
    foreach (int v in vks) Send((ushort)v, true);
  }
  public static void Type(string s) {
    foreach (char c in s) for (uint up = 0; up <= 2; up += 2) {
      var i = new IN[1]; i[0].type = 1;
      if (c == '\\n') { i[0].ki.vk = 13; i[0].ki.flags = up; } else { i[0].ki.scan = c; i[0].ki.flags = 4 | up; }
      if (SendInput(1, i, 40) != 1) throw new Exception("SendInput " + Marshal.GetLastWin32Error());
      Thread.Sleep(4);
    }
  }
}`;
const psFile = path.join(dir, 'step.ps1'), dll = path.join(dir, 'w.dll');
/** PowerShell 한 토막을 실행한다. $MAIN, $NOTE는 창 제목이다. */
function ps(script) {
  fs.writeFileSync(psFile, `\ufeff[Console]::OutputEncoding = [Text.Encoding]::UTF8; $ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes
$MAIN = 'FDS LITE 메모'; $NOTE = '포스트잇'
function Keys($k) { [Windows.Forms.SendKeys]::SendWait($k) }
if (Test-Path '${dll}') { Add-Type -Path '${dll}' }
${script}`);
  return execFileSync('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', psFile], { encoding: 'utf8', timeout: 60_000 }).trim();
}
const shot = (name) => {
  fs.mkdirSync(OUT, { recursive: true });
  ps(`$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size); $i.Save('${path.join(OUT, name + '.png')}')`);
};
/** 화면 읽기 프로그램이 보는 이름으로 버튼을 찾아 마우스로 누른다. */
const clickButton = (name) => ps(`$root = [Windows.Automation.AutomationElement]::FromHandle([W]::One($MAIN))
  foreach ($n in 1..20) {
    $e = $root.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) | ? { $_.Current.Name -like '${name}' -and $_.Current.BoundingRectangle.Width -gt 0 } | select -First 1
    if ($e) { break }; Start-Sleep -m 300
  }
  if (!$e) { throw '버튼을 찾지 못했습니다: ${name}' }
  $r = $e.Current.BoundingRectangle; [W]::Click($r.X + $r.Width / 2, $r.Y + $r.Height / 2); $e.Current.Name`);
const py = (code, ...args) => execFileSync('python', ['-B', '-X', 'utf8', '-c', code, ...args], { encoding: 'utf8' });
const query = (sql) => JSON.parse(py('import sqlite3,sys,json; print(json.dumps(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchall()))', path.join(data, 'fds_memo.db'), sql));
/** 조건이 맞을 때까지 기다린다. 끝내 안 맞으면 마지막 값을 보여 준다. */
async function until(read, want, ms = 8000) {
  let got;
  for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(150)) {
    try { got = read(); } catch (e) { got = String(e.message); }
    if (JSON.stringify(got) === JSON.stringify(want)) return;
  }
  shot('실패-' + Date.now());
  assert.deepEqual(got, want);
}
const count = (t) => ps(`[W]::Count(${t})`);

const log = (where = data) => fs.readFileSync(path.join(where, 'FDS-LITE-Memo-log.txt'), 'utf8');

function launch(env = {}) {
  const proc = spawn(path.join(app, path.basename(EXE)), { env: { ...process.env, APPDATA: dir, ...env } });
  proc.done = new Promise((ok) => proc.on('exit', ok));
  return proc;
}
async function start() {
  const proc = launch();
  await until(() => count('$MAIN'), '1', 40_000);
  await sleep(1500);
  return proc;
}
const exited = (proc, ms) => Promise.race([proc.done.then(() => true), sleep(ms).then(() => false)]);

test('EXE 하나로 실행된다', { timeout: 420_000 }, async (t) => {
  ps(`Add-Type -OutputAssembly '${dll}' -TypeDefinition @'\n${CSHARP}\n'@`);
  fs.mkdirSync(app);
  fs.copyFileSync(EXE, path.join(app, path.basename(EXE)));
  py(`import sys; sys.path.insert(0, sys.argv[1])
from database import LiteDatabase
d = LiteDatabase(sys.argv[2])
d.save_free_memo('첫 상담 메모\\n우체국 123456-12-654321\\n\\n══════ 2026-12-01 09:30:00 ══════\\n\\n이영희 대포통장 의심\\n국민은행 123456-04-998877 50만원')
n = d.create_sticky_note('#F8BBD0'); d.save_sticky_note(n, {'content': '옛 포스트잇', 'color': '#F8BBD0', 'pos_x': 300, 'pos_y': 300, 'width': 220, 'height': 160})
d.close()`, path.join(__dirname, '../../src'), path.join(app, 'data/lite_memo.db'));

  let proc = await start();
  let ok = true;
  // 앞 단계가 실패하면 뒤 단계의 결과는 뜻이 없으므로 멈춘다.
  const step = async (name, fn) => { if (ok) await t.test(name, async (s) => { ok = false; await fn(s); ok = true; }); };

  await step('이전 파이썬 버전의 메모와 포스트잇을 가져온다', async () => {
    assert.deepEqual(query('select count(*) from memos'), [[2]]);
    assert.deepEqual(query("select memo_date from memos where text like '이영희%'"), [['2026-12-01 09:30:00']]);
    await until(() => count('$NOTE'), '1');
  });
  await step('창이 화면 밖으로 나가지 않고, 포스트잇이 메인 창 앞에 보인다', async (s) => {
    const [win, area, front] = ps(`[W]::Rect($MAIN); $a = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
      "$($a.Left),$($a.Top),$($a.Right),$($a.Bottom)"; [W]::Order($NOTE) -lt [W]::Order($MAIN)`).split(/\r?\n/);
    const [l, top, r, b] = win.split(',').map(Number), [al, at, ar, ab] = area.split(',').map(Number);
    s.diagnostic(`창 ${win} / 화면 ${area}`);
    assert.ok(l >= al - 8 && top >= at && r <= ar + 8 && b <= ab + 8, `창 ${win}, 화면 ${area}`); // 8: Windows의 보이지 않는 테두리
    assert.equal(front, 'True');
  });
  await step('클릭하지 않아도 바로 입력되고 저절로 저장된다', async () => {
    assert.equal(ps('[W]::Front()'), 'FDS LITE 메모');
    ps(`[W]::Press(18, 13); Start-Sleep -m 300; [W]::Type("김민수 피해 접수\`n우체국 123456-12-111111 "); Start-Sleep -m 200; [W]::Type('1500000원 ')`);
    await until(() => query('select text from memos where id = 3'), [['김민수 피해 접수\n우체국 123456-12-111111 1,500,000원 (150만원) ']]);
    shot('1-메인');
  });
  await step('자판 위치 정보가 없는 키(RPA)로도 새 메모를 만든다', async () => {
    ps(`Keys '%{ENTER}'; Start-Sleep -m 300; [W]::Type('RPA 메모')`);
    await until(() => query('select text from memos where id = 4'), [['RPA 메모']]);
  });
  await step('저장하면 날짜가 지금 시각으로 바뀐다', async (s) => {
    const [[date]] = query('select memo_date from memos where id = 3');
    const at = (shift) => new Date(Date.now() + shift).toISOString().slice(0, 19).replace('T', ' ');
    const kst = at(9 * 3600e3), local = at(-new Date().getTimezoneOffset() * 60e3);
    const near = (a) => Math.abs(new Date(a) - new Date(date)) < 60_000;
    s.diagnostic(`저장 ${date} / 한국표준시 ${kst} / Windows 시각 ${local} → ${near(kst) ? '한국표준시' : 'Windows 시각'}`);
    assert.ok(near(kst) || near(local), date); // 표준시 서버가 막힌 곳에서는 Windows 시각을 쓴다
  });
  await step('검색해서 연 메모를 고치면 저장된다', async () => {
    ps(`Keys '^f'; Start-Sleep -m 200; [W]::Type('ㅇㅇㅎ 50만'); Start-Sleep -m 700; Keys '{DOWN}'; Start-Sleep -m 500`);
    shot('2-검색');
    ps(`Keys '{ENTER}'; Start-Sleep -m 400; Keys '^{END}'; [W]::Type(' 확인함')`);
    await until(() => query('select text from memos where id = 2'), [['이영희 대포통장 의심\n국민은행 123456-04-998877 50만원 확인함']]);
    assert.notEqual(query('select memo_date from memos where id = 2')[0][0], '2026-12-01 09:30:00');
  });
  await step('포스트잇을 만들면 그 창에 바로 쓸 수 있다', async () => {
    clickButton('*포스트잇 붙이기*');
    await until(() => count('$NOTE'), '2');
    await sleep(700);
    ps(`[W]::Type('회신 대기')`);
    await until(() => query('select content, memo_id from stickies where id = 2'), [['회신 대기', 2]]);
    shot('3-포스트잇');
  });
  await step('포스트잇 하나를 Alt+F4로 닫아도 나머지는 남고 방금 쓴 글이 저장된다', async () => {
    ps(`[W]::Type(' 14시'); Keys '%{F4}'`);
    await until(() => query('select content, is_open from stickies where id = 2'), [['회신 대기 14시', 0]]);
    assert.equal(count('$NOTE'), '1');
    assert.equal(proc.exitCode, null);
  });
  await step('항상 위를 켜면 메모장과 포스트잇이 함께 올라간다', async () => {
    const tops = () => ps('"$([W]::Top($MAIN)) $([W]::Top($NOTE))"');
    assert.equal(tops(), 'False False');
    clickButton('항상 위');
    await until(tops, 'True True');
    clickButton('항상 위');
    await until(tops, 'False False');
  });
  await step('한 번 더 실행하면 새로 뜨지 않고 기존 창을 쓴다', async () => {
    assert.ok(await exited(launch(), 8000));
    assert.equal(count('$MAIN'), '1');
    assert.match(log(), /또 실행되어/);
  });
  await step('쓰자마자 창을 닫아도 저장되고, 위치를 기억한다', async () => {
    ps(`[W]::Move($NOTE, 700, 420, 0, 0); [W]::Move($MAIN, 40, 30, 980, 640)`);
    await sleep(500);
    ps(`[W]::Click(500, 560); Keys '^{END}'; [W]::Type(' 마지막'); Keys '%{F4}'`);
    assert.ok(await exited(proc, 5000), '종료되지 않았습니다');
    assert.deepEqual(query('select text from memos where id = 2'), [['이영희 대포통장 의심\n국민은행 123456-04-998877 50만원 확인함 마지막']]);
    assert.deepEqual(query('select x, y, w, h from stickies where id = 1'), [[700, 420, 220, 160]]);
    assert.equal(fs.readdirSync(path.join(data, 'backups')).length, 1);

    proc = await start();
    await until(() => count('$NOTE'), '1');
    assert.equal(ps('[W]::Rect($MAIN)'), '40,30,1020,670');
    assert.match(ps('[W]::Rect($NOTE)'), /^700,420,/);
    shot('4-다시-실행');
    ps('[W]::Close($MAIN)');
    assert.ok(await exited(proc, 5000));
  });
  await step('실행 기록이 남고, 메모 내용과 계정 폴더는 들어 있지 않다', async (s) => {
    s.diagnostic('\n' + log());
    for (const line of [/시작: 버전 /, /WebView2 \d/, /화면 표시됨/, /정상 종료/]) assert.match(log(), line);
    for (const secret of ['이영희', '김민수', '123456', '회신', '마지막 ', os.homedir()]) assert.ok(!log().includes(secret), secret);
    assert.doesNotMatch(log(), /오류|멈춤|멈췄/);
  });
  await step('강제로 꺼지면 다음 실행 때 어디서 멈췄는지 기록한다', async () => {
    proc = await start();
    proc.kill();
    assert.ok(await exited(proc, 5000));
    proc = await start();
    assert.match(log(), /지난 실행이 종료 기록 없이 멈췄습니다.*마지막 기록: .*(외부 DLL|화면 표시됨)/);
    ps('[W]::Close($MAIN)');
    assert.ok(await exited(proc, 5000));
  });
  await step('메모 폴더를 쓸 수 없으면 이유를 보여 주고 임시 폴더에 기록한다', async () => {
    const file = path.join(dir, 'file'), temp = path.join(dir, 'temp');
    fs.writeFileSync(file, '');
    fs.mkdirSync(temp);
    proc = launch({ APPDATA: file, TEMP: temp, TMP: temp });
    await until(() => count('$MAIN'), '1');
    shot('5-폴더-오류');
    assert.match(log(temp), /메모 파일을 열 수 없습니다/);
    ps('[W]::Close($MAIN)');
    assert.ok(await exited(proc, 5000));
    assert.equal(proc.exitCode, 1);
  });
  // 이 PC의 실제 WebView2 폴더를 바꾸므로 자동 검사용 PC에서만 한다.
  if (process.env.CI) await step('WebView2 폴더가 망가져도 새 폴더로 시작한다', async (s) => {
    const profile = path.join(process.env.LOCALAPPDATA, 'kr.fdslite.memo');
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 300 });
    fs.mkdirSync(profile);
    fs.writeFileSync(path.join(profile, 'EBWebView'), '');
    const before = log().length, t0 = Date.now();
    proc = launch();
    await until(() => /화면 표시됨/.test(log().slice(before)), true, 100_000);
    s.diagnostic(`${Date.now() - t0}ms\n${log().slice(before)}`);
    shot('6-새-폴더');
    assert.ok(fs.existsSync(path.join(data, 'WebView2')));
    ps('[W]::Close($MAIN)');
    assert.ok(await exited(proc, 5000));
  });

  if (!ok) { shot('실패'); proc.kill(); }
  await sleep(500);
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
});
