# -*- coding: utf-8 -*-
"""
FDS LITE - Obsidian 스타일 Knowledge Graph View
메모 블록을 노드로, [[링크]]를 엣지로 시각화
"""

import math
import random
import tkinter as tk
from typing import Callable, Optional

import customtkinter as ctk

from src.utils.autocomplete import DEFAULT_FONT


class GraphNode:
    RADIUS = 28

    def __init__(self, node_id: str, label: str,
                 x: float = 0.0, y: float = 0.0,
                 is_main: bool = True):
        self.id = node_id
        self.label = label[:20]
        self.x = x
        self.y = y
        self.vx = 0.0
        self.vy = 0.0
        self.is_main = is_main  # True = memo block, False = referenced keyword
        self.canvas_oval = None
        self.canvas_text = None


class GraphEdge:
    def __init__(self, source_id: str, target_id: str):
        self.source_id = source_id
        self.target_id = target_id
        self.canvas_line = None


class KnowledgeGraphView(ctk.CTkToplevel):
    """
    Obsidian-style 지식 그래프 뷰
    - 노드: 메모 블록 및 참조 키워드
    - 엣지: [[링크]] 관계
    - 마우스 휠: 줌, 드래그: 팬
    - 노드 클릭: 해당 블록으로 이동
    """

    REPULSION = 6000.0
    ATTRACTION = 0.03
    DAMPING = 0.85
    SIM_STEPS = 140
    CENTER_PULL = 0.002
    MIN_SEP = GraphNode.RADIUS * 2 + 26  # 노드 간 최소 간격 (겹침 방지)

    def __init__(self, parent, db,
                 on_node_click: Optional[Callable] = None):
        super().__init__(parent)
        self.db = db
        self._on_node_click = on_node_click
        self.title("🕸 Knowledge Graph")
        self.geometry("800x600")
        self.transient(parent)

        self._nodes: dict[str, GraphNode] = {}
        self._edges: list[GraphEdge] = []
        self._scale = 1.0
        self._offset_x = 0.0
        self._offset_y = 0.0
        self._drag_start: Optional[tuple] = None
        self._hovered: Optional[str] = None

        self._build()
        self._load_data()
        self._layout()
        self._render()
        # 캔버스 크기가 확정된 뒤 화면에 꽉 맞게 자동 배치
        self.after(80, self._fit_view)

    # ──────────────────────────────
    # UI 구성
    # ──────────────────────────────
    def _build(self):
        toolbar = ctk.CTkFrame(self, height=40, fg_color=("gray88", "gray20"))
        toolbar.pack(fill="x")
        ctk.CTkLabel(toolbar, text="🕸 Knowledge Graph",
                     font=ctk.CTkFont(size=13, weight="bold")).pack(side="left", padx=12, pady=8)
        ctk.CTkButton(toolbar, text="🔄 새로고침",
                      width=90, height=28,
                      command=self._refresh).pack(side="right", padx=8, pady=6)
        ctk.CTkLabel(toolbar,
                     text="마우스 휠: 줌  |  드래그: 이동  |  클릭: 블록 이동",
                     text_color="gray50",
                     font=ctk.CTkFont(size=10)).pack(side="right", padx=4)

        is_dark = ctk.get_appearance_mode() == "Dark"
        self._canvas = tk.Canvas(
            self,
            bg="#12121E" if is_dark else "#F0F4F8",
            highlightthickness=0
        )
        self._canvas.pack(fill="both", expand=True)

        self._canvas.bind("<ButtonPress-1>",   self._on_mouse_press)
        self._canvas.bind("<B1-Motion>",        self._on_mouse_drag)
        self._canvas.bind("<ButtonRelease-1>", self._on_mouse_release)
        self._canvas.bind("<MouseWheel>",       self._on_wheel)
        self._canvas.bind("<Button-4>",         self._on_wheel)  # Linux
        self._canvas.bind("<Button-5>",         self._on_wheel)  # Linux
        self._canvas.bind("<Motion>",           self._on_hover)

        # 범례
        legend = ctk.CTkFrame(self, height=30, fg_color=("gray85", "gray22"))
        legend.pack(fill="x", side="bottom")
        ctk.CTkLabel(legend, text="● 메모 블록   ○ 참조 키워드",
                     font=ctk.CTkFont(size=10),
                     text_color="gray50").pack(side="left", padx=10, pady=5)

    # ──────────────────────────────
    # 데이터 로드
    # ──────────────────────────────
    def _load_data(self):
        self._nodes.clear()
        self._edges.clear()

        blocks = self.db.get_all_blocks()
        links = self.db.get_all_links()

        # 노드 생성 (블록)
        for b in blocks:
            nid = f"block_{b['id']}"
            label = b.get('title', '') or f"블록{b['id']}"
            self._nodes[nid] = GraphNode(
                nid, label,
                x=random.uniform(100, 700),
                y=random.uniform(100, 500),
                is_main=True
            )
            self._nodes[nid].block_id = b['id']

        # 엣지 + 참조 키워드 노드
        for link in links:
            src_nid = f"block_{link['source_id']}"
            kw = link.get('target_kw', '')
            target_id = link.get('target_id')

            if target_id:
                tgt_nid = f"block_{target_id}"
            else:
                tgt_nid = f"kw_{kw}"
                if tgt_nid not in self._nodes:
                    self._nodes[tgt_nid] = GraphNode(
                        tgt_nid, kw,
                        x=random.uniform(100, 700),
                        y=random.uniform(100, 500),
                        is_main=False
                    )
                    self._nodes[tgt_nid].block_id = None

            if src_nid in self._nodes and tgt_nid in self._nodes:
                self._edges.append(GraphEdge(src_nid, tgt_nid))

    # ──────────────────────────────
    # Force-directed 레이아웃
    # ──────────────────────────────
    def _layout(self):
        nodes = list(self._nodes.values())
        n = len(nodes)
        if n == 0:
            return

        # 초기 배치: 격자형으로 고르게 펼쳐 시작 (중앙 뭉침/겹침 방지)
        cols = max(1, int(math.ceil(math.sqrt(n))))
        spacing = self.MIN_SEP + 30
        for i, node in enumerate(nodes):
            r, c = divmod(i, cols)
            node.x = c * spacing
            node.y = r * spacing
            node.vx = node.vy = 0.0

        rows = math.ceil(n / cols)
        cx = (cols - 1) * spacing / 2
        cy = (rows - 1) * spacing / 2

        # 노드가 많으면 반복 횟수를 줄여 UI 멈춤 방지 (격자+충돌해소로 품질 유지)
        steps = self.SIM_STEPS if n <= 120 else max(50, int(self.SIM_STEPS * 120 / n))
        for _ in range(steps):
            # 척력 (모든 쌍)
            for i in range(n):
                a = nodes[i]
                for j in range(i + 1, n):
                    b = nodes[j]
                    dx = a.x - b.x
                    dy = a.y - b.y
                    dist = max(math.hypot(dx, dy), 0.01)
                    force = self.REPULSION / (dist * dist)
                    fx = force * dx / dist
                    fy = force * dy / dist
                    a.vx += fx; a.vy += fy
                    b.vx -= fx; b.vy -= fy

            # 인력 (엣지)
            for edge in self._edges:
                src = self._nodes.get(edge.source_id)
                tgt = self._nodes.get(edge.target_id)
                if not src or not tgt:
                    continue
                dx = tgt.x - src.x
                dy = tgt.y - src.y
                dist = max(math.hypot(dx, dy), 0.01)
                force = self.ATTRACTION * dist
                fx = force * dx / dist
                fy = force * dy / dist
                src.vx += fx; src.vy += fy
                tgt.vx -= fx; tgt.vy -= fy

            # 중심 인력 (약하게 — 흩어짐 방지) + 속도 적분
            for node in nodes:
                node.vx += (cx - node.x) * self.CENTER_PULL
                node.vy += (cy - node.y) * self.CENTER_PULL
                node.vx *= self.DAMPING
                node.vy *= self.DAMPING
                node.x += node.vx
                node.y += node.vy

            # 충돌 해소: 최소 간격보다 가까운 노드는 서로 밀어냄 (겹침 제거)
            for i in range(n):
                a = nodes[i]
                for j in range(i + 1, n):
                    b = nodes[j]
                    dx = a.x - b.x
                    dy = a.y - b.y
                    dist = math.hypot(dx, dy)
                    if dist < self.MIN_SEP:
                        if dist < 0.01:
                            # 완전히 겹친 경우 인덱스로 결정적 분리
                            dx, dy, dist = (i - j) or 1.0, (i + j) or 1.0, 1.0
                        push = (self.MIN_SEP - dist) / 2.0
                        ux = dx / dist
                        uy = dy / dist
                        a.x += ux * push; a.y += uy * push
                        b.x -= ux * push; b.y -= uy * push

    def _fit_view(self):
        """모든 노드가 캔버스에 꽉 차도록 스케일·오프셋 자동 조정"""
        if not self._nodes:
            return
        self._canvas.update_idletasks()
        cw = self._canvas.winfo_width()
        ch = self._canvas.winfo_height()
        if cw < 10 or ch < 10:
            self.after(80, self._fit_view)
            return

        xs = [nd.x for nd in self._nodes.values()]
        ys = [nd.y for nd in self._nodes.values()]
        minx, maxx = min(xs), max(xs)
        miny, maxy = min(ys), max(ys)
        span_w = (maxx - minx) or 1.0
        span_h = (maxy - miny) or 1.0

        margin = 100  # 노드 반지름 + 여백
        scale = min((cw - margin) / span_w, (ch - margin) / span_h, 2.0)
        self._scale = max(0.2, scale)
        self._offset_x = cw / 2 - (minx + maxx) / 2 * self._scale
        self._offset_y = ch / 2 - (miny + maxy) / 2 * self._scale
        self._render()

    # ──────────────────────────────
    # 렌더링
    # ──────────────────────────────
    def _render(self):
        c = self._canvas
        c.delete("all")
        is_dark = ctk.get_appearance_mode() == "Dark"

        def to_screen(x, y):
            sx = x * self._scale + self._offset_x
            sy = y * self._scale + self._offset_y
            return sx, sy

        # 엣지 그리기
        edge_color = "#3A4A5C" if is_dark else "#B0BEC5"
        for edge in self._edges:
            src = self._nodes.get(edge.source_id)
            tgt = self._nodes.get(edge.target_id)
            if not src or not tgt:
                continue
            sx, sy = to_screen(src.x, src.y)
            tx, ty = to_screen(tgt.x, tgt.y)
            line = c.create_line(
                sx, sy, tx, ty,
                fill=edge_color, width=1.5, smooth=True,
                tags="edge"
            )
            edge.canvas_line = line

        # 노드 그리기
        r = GraphNode.RADIUS * self._scale
        for nid, node in self._nodes.items():
            sx, sy = to_screen(node.x, node.y)
            is_hovered = (nid == self._hovered)

            if node.is_main:
                fill = "#2979FF" if not is_hovered else "#82B1FF"
                outline = "#FFFFFF" if is_dark else "#1A237E"
                text_col = "white"
            else:
                fill = "#37474F" if not is_hovered else "#546E7A"
                outline = "#90A4AE"
                text_col = "#B0BEC5"

            oval = c.create_oval(
                sx - r, sy - r, sx + r, sy + r,
                fill=fill, outline=outline, width=2,
                tags=("node", f"node_{nid}")
            )
            node.canvas_oval = oval

            # 레이블
            font_size = max(8, int(9 * self._scale))
            txt = c.create_text(
                sx, sy, text=node.label,
                fill=text_col,
                font=(DEFAULT_FONT, font_size),
                width=int(r * 2.2),
                tags=("node_text", f"text_{nid}")
            )
            node.canvas_text = txt

            # 클릭 이벤트
            c.tag_bind(f"node_{nid}", "<Button-1>",
                       lambda e, n=node: self._node_clicked(n))
            c.tag_bind(f"text_{nid}", "<Button-1>",
                       lambda e, n=node: self._node_clicked(n))

    # ──────────────────────────────
    # 이벤트
    # ──────────────────────────────
    def _node_clicked(self, node: GraphNode):
        if node.is_main and hasattr(node, 'block_id') and self._on_node_click:
            self._on_node_click(node.block_id)

    def _on_mouse_press(self, event):
        self._drag_start = (event.x, event.y)

    def _on_mouse_drag(self, event):
        if self._drag_start:
            dx = event.x - self._drag_start[0]
            dy = event.y - self._drag_start[1]
            self._offset_x += dx
            self._offset_y += dy
            self._drag_start = (event.x, event.y)
            self._render()

    def _on_mouse_release(self, event):
        self._drag_start = None

    def _on_wheel(self, event):
        if event.num == 4:
            delta = 120
        elif event.num == 5:
            delta = -120
        else:
            delta = event.delta

        factor = 1.1 if delta > 0 else 0.9
        mx, my = event.x, event.y
        self._offset_x = mx - (mx - self._offset_x) * factor
        self._offset_y = my - (my - self._offset_y) * factor
        self._scale *= factor
        self._scale = max(0.2, min(self._scale, 5.0))
        self._render()

    def _on_hover(self, event):
        c = self._canvas
        items = c.find_overlapping(event.x - 2, event.y - 2,
                                   event.x + 2, event.y + 2)
        prev = self._hovered
        self._hovered = None
        for item in items:
            tags = c.gettags(item)
            for tag in tags:
                if tag.startswith("node_block_") or tag.startswith("node_kw_"):
                    self._hovered = tag[5:]  # remove "node_"
                    break
        if self._hovered != prev:
            self._render()

    def _refresh(self):
        self._load_data()
        self._layout()
        self._fit_view()
