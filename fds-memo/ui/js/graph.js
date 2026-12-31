// [[링크]]로 이어진 메모 관계도. 휠: 확대, 끌기: 이동, 클릭: 메모 열기
import { h } from './api.js';

let g = null;

export function closeGraph() {
  g?.stop();
  g = null;
}

export function openGraph(box, data, act) {
  closeGraph();
  const canvas = h('canvas', {}), ctx = canvas.getContext('2d');
  const all = h('input', { type: 'checkbox', onchange: () => build() });
  const empty = h('div.graph-empty', { hidden: true }, '연결된 메모가 없습니다.', h('br'), '본문에 [[다른 메모 제목]]을 적으면 여기에 이어집니다.');
  box.replaceChildren(canvas, h('div.graph-bar', {}, h('h2', {}, '메모 관계도'), h('label', {}, all, '연결 없는 메모도 보기')), empty);
  let nodes = [], edges = [], view = { x: 0, y: 0, k: 1 }, hover = null;

  function build() {
    const map = new Map(data.nodes.map((n) => [n.id, { ...n, label: n.title || '제목 없음', deg: 0, memo: true }]));
    edges = data.edges.map((e) => {
      const key = e.to ?? 'w:' + e.word;
      if (!map.has(key)) map.set(key, { id: key, label: e.word, word: e.word, deg: 0 });
      const [a, b] = [map.get(e.from), map.get(key)];
      a.deg++; b.deg++;
      return { a, b };
    });
    nodes = [...map.values()].filter((n) => n.deg || all.checked);
    empty.hidden = nodes.length > 0;
    layout();
    fit();
    draw();
  }

  /** 서로 밀고, 이어진 것끼리 당기는 배치 */
  function layout() {
    const n = nodes.length, spread = 60 * Math.sqrt(n || 1);
    nodes.forEach((p, i) => { const a = i * 2.39996, r = spread * Math.sqrt((i + 0.5) / n); p.x = r * Math.cos(a); p.y = r * Math.sin(a); p.vx = p.vy = 0; });
    const steps = Math.min(260, Math.ceil(4e7 / (n * n + 1)) + 20);
    for (let s = 0; s < steps; s++) {
      const heat = 1 - s / steps;
      for (let i = 0; i < n; i++) {
        for (let j = i + 1; j < n; j++) {
          const a = nodes[i], b = nodes[j];
          const dx = a.x - b.x || 0.1, dy = a.y - b.y || 0.1, d2 = Math.max(dx * dx + dy * dy, 60), f = 9000 / d2 / Math.sqrt(d2);
          a.vx += dx * f; a.vy += dy * f; b.vx -= dx * f; b.vy -= dy * f;
        }
      }
      for (const { a, b } of edges) {
        const dx = b.x - a.x, dy = b.y - a.y;
        const d = Math.hypot(dx, dy) || 1, f = ((d - 130) / d) * 0.05;
        a.vx += dx * f; a.vy += dy * f; b.vx -= dx * f; b.vy -= dy * f;
      }
      for (const p of nodes) {
        p.vx = (p.vx - p.x * 0.012) * 0.82; p.vy = (p.vy - p.y * 0.012) * 0.82;
        const v = Math.hypot(p.vx, p.vy), max = 40 * heat + 1, k = v > max ? max / v : 1;
        p.x += p.vx * k; p.y += p.vy * k;
      }
    }
  }

  function fit() {
    if (!nodes.length) return;
    const xs = nodes.map((p) => p.x), ys = nodes.map((p) => p.y);
    const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
    const w = canvas.clientWidth, H = canvas.clientHeight;
    view.k = Math.min(1.5, Math.max(0.15, Math.min(w / (x1 - x0 + 260), H / (y1 - y0 + 200))));
    view.x = w / 2 - ((x0 + x1) / 2) * view.k;
    view.y = H / 2 - ((y0 + y1) / 2) * view.k + 10;
  }

  const radius = (p) => (p.memo ? 7 : 5) + Math.min(9, p.deg * 1.6);

  function draw() {
    const dpr = devicePixelRatio, w = canvas.clientWidth, H = canvas.clientHeight;
    canvas.width = w * dpr; canvas.height = H * dpr;
    const css = getComputedStyle(document.documentElement), c = (n) => css.getPropertyValue(n).trim();
    ctx.setTransform(dpr * view.k, 0, 0, dpr * view.k, dpr * view.x, dpr * view.y);
    const near = new Set(hover ? [hover] : []);
    if (hover) edges.forEach((e) => { if (e.a === hover) near.add(e.b); if (e.b === hover) near.add(e.a); });
    for (const e of edges) {
      const on = hover && (e.a === hover || e.b === hover);
      ctx.strokeStyle = on ? c('--accent') : c('--ink3');
      ctx.globalAlpha = on ? 0.9 : hover ? 0.15 : 0.45;
      ctx.lineWidth = (on ? 2 : 1.2) / view.k;
      ctx.beginPath(); ctx.moveTo(e.a.x, e.a.y); ctx.lineTo(e.b.x, e.b.y); ctx.stroke();
    }
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    ctx.font = `${13 / view.k}px ${c('--ui')}`;
    for (const p of nodes) {
      ctx.globalAlpha = hover && !near.has(p) ? 0.25 : 1;
      ctx.beginPath(); ctx.arc(p.x, p.y, radius(p), 0, 7);
      if (p.memo) { ctx.fillStyle = c('--accent'); ctx.fill(); }
      else { ctx.fillStyle = c('--paper'); ctx.fill(); ctx.strokeStyle = c('--ink3'); ctx.lineWidth = 1.6; ctx.stroke(); }
      if (view.k > 0.45 || near.has(p)) {
        const t = p.label.length > 16 && p !== hover ? p.label.slice(0, 15) + '…' : p.label;
        ctx.lineWidth = 4 / view.k; ctx.lineJoin = 'round';
        ctx.strokeStyle = c('--paper'); ctx.strokeText(t, p.x, p.y + radius(p) + 4);
        ctx.fillStyle = p.memo ? c('--ink') : c('--ink2'); ctx.fillText(t, p.x, p.y + radius(p) + 4);
      }
    }
    ctx.globalAlpha = 1;
  }

  const at = (e) => {
    const x = (e.offsetX - view.x) / view.k, y = (e.offsetY - view.y) / view.k;
    return nodes.findLast((p) => Math.hypot(p.x - x, p.y - y) <= radius(p) + 5 / view.k);
  };
  let drag = null;
  canvas.onpointerdown = (e) => { drag = { x: e.offsetX, y: e.offsetY, moved: false }; canvas.setPointerCapture(e.pointerId); };
  canvas.onpointermove = (e) => {
    if (drag) {
      const dx = e.offsetX - drag.x, dy = e.offsetY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) < 4) return;
      Object.assign(drag, { x: e.offsetX, y: e.offsetY, moved: true });
      view.x += dx; view.y += dy;
      return draw();
    }
    const p = at(e) ?? null;
    if (p !== hover) { hover = p; canvas.classList.toggle('over', !!p); draw(); }
  };
  canvas.onpointerup = (e) => {
    const p = drag && !drag.moved && at(e);
    drag = null;
    if (p) p.memo ? act.open(p.id) : act.search(p.word);
  };
  canvas.onwheel = (e) => {
    if (e.ctrlKey) return;
    e.preventDefault();
    const k = Math.min(5, Math.max(0.1, view.k * (e.deltaY < 0 ? 1.12 : 0.89))), r = k / view.k;
    view.x = e.offsetX - (e.offsetX - view.x) * r;
    view.y = e.offsetY - (e.offsetY - view.y) * r;
    view.k = k;
    draw();
  };
  const size = new ResizeObserver(() => { fit(); draw(); });
  size.observe(canvas);
  addEventListener('themechange', draw);
  g = { stop() { size.disconnect(); removeEventListener('themechange', draw); box.replaceChildren(); } };
  build();
}
