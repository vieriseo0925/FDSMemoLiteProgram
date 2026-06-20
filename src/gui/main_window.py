# -*- coding: utf-8 -*-
"""
FDS LITE 메모 - 메인 윈도우
사이드바(케이스 목록) + 에디터 + 검색 + 포스트잇 + 그래프 뷰
"""

import re
import tkinter as tk
from datetime import datetime
from typing import Optional

import customtkinter as ctk

from src.database import LiteDatabase
from src.gui.editor import LiteRichTextEditor, BLOCK_SEP_PATTERN, WIKI_LINK_PATTERN
from src.gui.sticky_notes import StickyNoteManager
from src.utils.autocomplete import detect_po_account, DEFAULT_FONT


class SearchBar(ctk.CTkFrame):
    """통합 검색 바"""

    def __init__(self, parent, on_search, **kwargs):
        super().__init__(parent, fg_color=("gray88", "gray20"), **kwargs)
        self._on_search = on_search
        self._build()

    def _build(self):
        # 통합 검색어 입력 (계좌번호·이름·내용 모두 본문에서 검색)
        self._keyword = ctk.CTkEntry(
            self, placeholder_text="🔍 전체 검색 (메모 내용, 계좌번호, 이름...)",
            height=32
        )
        self._keyword.pack(side="left", fill="x", expand=True,
                           padx=(10, 4), pady=6)
        self._keyword.bind("<Return>", lambda e: self._search())

        ctk.CTkButton(
            self, text="검색", width=70, height=32,
            fg_color="#2979FF", hover_color="#1565C0",
            command=self._search
        ).pack(side="left", padx=4, pady=6)

        ctk.CTkButton(
            self, text="초기화", width=60, height=32,
            fg_color=("gray65", "gray35"),
            command=self._clear
        ).pack(side="left", padx=(2, 10), pady=6)

    def _search(self):
        self._on_search(keyword=self._keyword.get().strip())

    def _clear(self):
        try:
            self._keyword.delete(0, "end")
        except Exception:
            pass
        self._on_search()

    def get_keyword(self) -> str:
        return self._keyword.get().strip()


class BlockSidebar(ctk.CTkFrame):
    """왼쪽 케이스 목록 사이드바"""

    ITEM_H = 56

    def __init__(self, parent, on_block_click, on_new_block, **kwargs):
        super().__init__(parent, width=200, fg_color=("gray90", "gray18"), **kwargs)
        self._on_block_click = on_block_click
        self._on_new_block = on_new_block
        self._blocks: list[dict] = []
        self._active_idx: Optional[int] = None
        self._build()

    def _build(self):
        # 헤더
        hdr = ctk.CTkFrame(self, fg_color=("gray82", "gray22"), height=42)
        hdr.pack(fill="x")
        hdr.pack_propagate(False)
        ctk.CTkLabel(hdr, text="📋 케이스 목록",
                     font=ctk.CTkFont(size=12, weight="bold")).pack(
            side="left", padx=10, pady=10)
        ctk.CTkButton(
            hdr, text="+", width=28, height=26,
            fg_color="#00897B", hover_color="#004D40",
            font=ctk.CTkFont(size=16, weight="bold"),
            command=self._on_new_block
        ).pack(side="right", padx=6, pady=7)

        # 스크롤 목록
        self._scroll = ctk.CTkScrollableFrame(
            self, fg_color="transparent", width=190)
        self._scroll.pack(fill="both", expand=True, padx=2, pady=2)

    def refresh(self, blocks: list[dict], active_idx: Optional[int] = None):
        self._blocks = blocks
        self._active_idx = active_idx
        for w in self._scroll.winfo_children():
            w.destroy()

        if not blocks:
            ctk.CTkLabel(
                self._scroll,
                text="메모가 없습니다.\nAlt+Enter로\n케이스 구분",
                text_color="gray50",
                font=ctk.CTkFont(size=11),
                justify="center"
            ).pack(pady=20)
            return

        cur_date = None
        for i, block in enumerate(blocks):
            date_str = block.get('memo_date', '')[:10]
            if date_str != cur_date:
                cur_date = date_str
                ctk.CTkLabel(
                    self._scroll,
                    text=f"📅 {date_str}",
                    font=ctk.CTkFont(size=10, weight="bold"),
                    text_color=("gray40", "gray60"),
                    anchor="w"
                ).pack(fill="x", padx=6, pady=(8, 2))

            is_active = (i == active_idx)
            card = ctk.CTkFrame(
                self._scroll,
                fg_color=("#DDEEFF" if is_active else ("gray88", "gray25")),
                corner_radius=6,
                border_width=2 if is_active else 0,
                border_color="#2979FF" if is_active else ("gray78", "gray30"),
                height=self.ITEM_H
            )
            card.pack(fill="x", padx=4, pady=2)
            card.pack_propagate(False)

            title = block.get('title', '') or f"케이스 {i + 1}"
            po = block.get('po_account', '')

            ctk.CTkLabel(
                card,
                text=f"  {title[:22]}",
                anchor="w",
                font=ctk.CTkFont(size=11, weight="bold" if is_active else "normal"),
                text_color="#1A237E" if is_active else ("gray15", "gray90")
            ).pack(anchor="w", padx=4, pady=(6, 0))

            if po:
                ctk.CTkLabel(
                    card,
                    text=f"  🏦 {po}",
                    anchor="w",
                    font=ctk.CTkFont(size=9),
                    text_color="gray50"
                ).pack(anchor="w", padx=4)

            card.bind("<Button-1>", lambda e, idx=i: self._on_block_click(idx))
            for child in card.winfo_children():
                child.bind("<Button-1>", lambda e, idx=i: self._on_block_click(idx))

    def set_active(self, idx: int):
        self._active_idx = idx
        self.refresh(self._blocks, idx)


class LiteMainWindow(ctk.CTkFrame):
    """
    FDS LITE 메인 윈도우

    레이아웃:
    ┌─────────────────────────────────────────────────────┐
    │  헤더 (제목, 포스트잇, 그래프, 설정 버튼)           │
    ├─────────────────────────────────────────────────────┤
    │  검색 바                                            │
    ├──────────┬──────────────────────────────────────────┤
    │  사이드바 │  에디터 (RichTextEditor)                 │
    │  (케이스) │                                          │
    │          │                                          │
    ├──────────┴──────────────────────────────────────────┤
    │  상태 바 (저장 시각, 단축키 안내)                    │
    └─────────────────────────────────────────────────────┘
    """

    AUTO_SAVE_MS = 5000  # 5초 자동 저장

    def __init__(self, parent, **kwargs):
        super().__init__(parent, **kwargs)
        self.configure(fg_color="transparent")

        self.db = LiteDatabase()
        self.sticky_mgr = StickyNoteManager(parent, self.db)
        self._save_timer = None
        self._graph_win = None
        self._current_search: dict = {}
        # 에디터 블록 인덱스 → DB 블록 id 매핑 (본문 순서 유지)
        self._block_ids: list[int] = []
        # 메모장 항상 위 표시 상태 (설정에서 복원)
        self._always_on_top = self.db.get_setting('always_on_top', '0') == '1'

        self.grid_columnconfigure(0, weight=1)
        self.grid_rowconfigure(2, weight=1)

        self._build_header()
        self._build_search_bar()
        self._build_body()
        self._build_status_bar()

        # 콘텐츠 로드
        self._load_memo()

        # 자동 저장
        self._schedule_auto_save()

        # 포스트잇 복원
        self.sticky_mgr.restore_all()

        # 항상 위 설정 복원 적용
        self._apply_always_on_top()

    # ──────────────────────────────
    # 항상 위 (always on top)
    # ──────────────────────────────
    def _toggle_always_on_top(self):
        self._always_on_top = not self._always_on_top
        self.db.set_setting('always_on_top', '1' if self._always_on_top else '0')
        self._apply_always_on_top()

    def _apply_always_on_top(self):
        root = self._find_root()
        try:
            root.attributes("-topmost", self._always_on_top)
        except Exception:
            pass
        # 포스트잇도 함께 최상단으로 (메모장에 가려지지 않도록)
        self.sticky_mgr.set_all_topmost(self._always_on_top)
        if self._always_on_top:
            self._top_btn.configure(text="📌 항상위 ON", fg_color="#D32F2F")
        else:
            self._top_btn.configure(text="📌 항상위", fg_color="#455A64")

    # ──────────────────────────────
    # UI 구성
    # ──────────────────────────────
    def _build_header(self):
        hdr = ctk.CTkFrame(self, height=52,
                           fg_color=("#1E2736", "#141A24"),
                           corner_radius=0)
        hdr.grid(row=0, column=0, sticky="ew")
        hdr.grid_propagate(False)

        ctk.CTkLabel(
            hdr,
            text="📝 FDS LITE 메모",
            font=ctk.CTkFont(size=16, weight="bold"),
            text_color="#E3F2FD"
        ).pack(side="left", padx=16, pady=12)

        # 오른쪽 버튼들
        btn_cfg = [
            ("🕸 그래프", self._open_graph,   "#37474F"),
            ("⚙ 설정",   self._open_settings, "#455A64"),
        ]
        for text, cmd, color in reversed(btn_cfg):
            ctk.CTkButton(
                hdr, text=text, width=90, height=32,
                fg_color=color, hover_color="#263238",
                font=ctk.CTkFont(size=12),
                command=cmd
            ).pack(side="right", padx=6, pady=10)

        # 항상 위 토글 버튼
        self._top_btn = ctk.CTkButton(
            hdr, text="📌 항상위", width=90, height=32,
            fg_color="#455A64", hover_color="#263238",
            font=ctk.CTkFont(size=12),
            command=self._toggle_always_on_top
        )
        self._top_btn.pack(side="right", padx=6, pady=10)

        # 포스트잇 버튼 (강조)
        ctk.CTkButton(
            hdr, text="🗒 포스트잇", width=110, height=36,
            fg_color="#F57F17", hover_color="#E65100",
            font=ctk.CTkFont(size=13, weight="bold"),
            command=self._open_sticky_notes
        ).pack(side="right", padx=4, pady=8)

        # 현재 날짜/시각
        self._clock_lbl = ctk.CTkLabel(
            hdr, text="",
            font=ctk.CTkFont(size=11),
            text_color="#90A4AE"
        )
        self._clock_lbl.pack(side="right", padx=10)
        self._update_clock()

    def _build_search_bar(self):
        self._search_bar = SearchBar(self, on_search=self._on_search)
        self._search_bar.grid(row=1, column=0, sticky="ew")

    def _build_body(self):
        body = ctk.CTkFrame(self, fg_color="transparent")
        body.grid(row=2, column=0, sticky="nsew")
        body.grid_columnconfigure(1, weight=1)
        body.grid_rowconfigure(0, weight=1)

        # 사이드바
        self._sidebar = BlockSidebar(
            body,
            on_block_click=self._on_block_click,
            on_new_block=self._insert_new_block
        )
        self._sidebar.grid(row=0, column=0, sticky="nsew", padx=(4, 0), pady=4)

        # 에디터 컨테이너
        editor_frame = ctk.CTkFrame(
            body,
            fg_color=("gray92", "gray16"),
            corner_radius=10,
            border_width=1,
            border_color=("gray78", "gray28")
        )
        editor_frame.grid(row=0, column=1, sticky="nsew", padx=4, pady=4)
        editor_frame.grid_columnconfigure(0, weight=1)
        editor_frame.grid_rowconfigure(0, weight=1)

        self._editor = LiteRichTextEditor(
            editor_frame,
            db=self.db,
            on_block_insert=self._on_editor_block_insert,
            on_link_click=self._on_wiki_link_click,
            fg_color="transparent"
        )
        self._editor.grid(row=0, column=0, sticky="nsew", padx=1, pady=1)

        # Ctrl+S → 저장
        self._editor.editor.bind("<Control-s>",
                                 lambda e: self._save_memo() or "break")
        # Ctrl+F → 검색창 포커스
        self._editor.editor.bind(
            "<Control-f>",
            lambda e: self._search_bar._keyword.focus_set() or "break"
        )
        # 내용 변경 시 사이드바 갱신 (1.5초 딜레이)
        # add="+" 필수: 에디터 자체의 KeyRelease 핸들러(자동완성/서식)를 덮어쓰지 않도록
        self._editor.editor.bind("<KeyRelease>", self._on_content_change, add="+")

    def _build_status_bar(self):
        sb = ctk.CTkFrame(self, height=32,
                          fg_color=("gray84", "gray20"),
                          corner_radius=0)
        sb.grid(row=3, column=0, sticky="ew")
        sb.grid_propagate(False)

        self._status_lbl = ctk.CTkLabel(
            sb, text="준비",
            font=ctk.CTkFont(size=11),
            text_color=("gray40", "gray70"),
            anchor="w"
        )
        self._status_lbl.pack(side="left", padx=12, pady=6)

        shortcuts = ("Alt+Enter: 케이스 구분  |  [[링크]]: Obsidian 연결  "
                     "|  Ctrl+S: 저장  |  Ctrl+F: 검색")
        ctk.CTkLabel(
            sb, text=shortcuts,
            font=ctk.CTkFont(size=9),
            text_color=("gray55", "gray55"),
            anchor="e"
        ).pack(side="right", padx=12, pady=6)

    # ──────────────────────────────
    # 시계
    # ──────────────────────────────
    def _update_clock(self):
        now = datetime.now().strftime('%Y-%m-%d  %H:%M:%S')
        self._clock_lbl.configure(text=now)
        self.after(1000, self._update_clock)

    # ──────────────────────────────
    # 메모 로드 / 저장
    # ──────────────────────────────
    def _load_memo(self):
        content = self.db.load_free_memo()
        self._editor.set_content(content)
        self._index_blocks()
        self._refresh_sidebar()
        self._set_status("메모 로드 완료")

    def _save_memo(self):
        content = self._editor.get_content()
        self.db.save_free_memo(content)
        self._index_blocks()
        self._refresh_sidebar()
        now = datetime.now().strftime('%H:%M:%S')
        self._set_status(f"💾 저장됨  {now}")

    def _index_blocks(self):
        """에디터 블록을 파싱해 DB에 메타데이터 저장 (전체 재인덱싱)"""
        blocks = self._editor.get_blocks()
        # 기존 블록/링크 전부 삭제 후 본문 순서대로 재생성 (중복 누적 방지)
        self.db.clear_all_blocks()
        self._block_ids = []

        for b in blocks:
            # 계좌번호 재추출
            po_accounts = detect_po_account(b['content'])
            po_account = po_accounts[0]['raw'] if po_accounts else ''

            bid = self.db.upsert_block({
                'title': b['title'],
                'content': b['content'][:500],  # 인덱스용 발췌
                'po_account': po_account,
                'memo_date': b['memo_date'],
                'tags': [],
            })
            self._block_ids.append(bid)

        # 모든 블록 생성 후 링크 저장 (제목 매칭 정확도 확보)
        for b, bid in zip(blocks, self._block_ids):
            if b.get('links'):
                self.db.save_links(bid, b['links'])

    def _autosave_interval_ms(self) -> int:
        try:
            sec = int(self.db.get_setting('autosave_sec', '5'))
        except (ValueError, TypeError):
            sec = 5
        sec = max(2, sec)  # 최소 2초
        return sec * 1000

    def _schedule_auto_save(self):
        if self._save_timer:
            self.after_cancel(self._save_timer)
        self._save_timer = self.after(self._autosave_interval_ms(), self._auto_save)

    def _auto_save(self):
        self._save_memo()
        self._schedule_auto_save()

    # ──────────────────────────────
    # 사이드바 갱신
    # ──────────────────────────────
    def _refresh_sidebar(self, active_idx: Optional[int] = None):
        blocks = self._editor.get_blocks()
        self._sidebar.refresh(blocks, active_idx)

    # ──────────────────────────────
    # 이벤트 핸들러
    # ──────────────────────────────
    def _on_content_change(self, event=None):
        # 타이핑 중 너무 자주 갱신 방지 (1.5초 딜레이)
        if hasattr(self, '_sidebar_timer'):
            self.after_cancel(self._sidebar_timer)
        self._sidebar_timer = self.after(1500, self._refresh_sidebar)

    def _on_block_click(self, block_idx: int):
        self._editor.jump_to_block(block_idx)
        self._sidebar.set_active(block_idx)
        # 해당 블록의 포스트잇 표시 (본문 순서 ↔ DB id 매핑)
        if 0 <= block_idx < len(self._block_ids):
            self.sticky_mgr.show_notes_for_block(self._block_ids[block_idx])

    def _on_editor_block_insert(self):
        self.after(200, self._refresh_sidebar)

    def _on_wiki_link_click(self, keyword: str):
        """[[링크]] 클릭 시 해당 키워드 검색"""
        self._search_bar._keyword.delete(0, "end")
        self._search_bar._keyword.insert(0, keyword)
        count = self._editor.highlight_search(keyword)
        self._set_status(f"'[[{keyword}]]' 검색: {count}건 하이라이트")

    def _insert_new_block(self):
        """사이드바 + 버튼 클릭 → 에디터에 블록 구분선 삽입"""
        self._editor._insert_block_separator()
        self._editor.editor.focus_set()

    # ──────────────────────────────
    # 검색
    # ──────────────────────────────
    def _on_search(self, keyword: str = '', po_account: str = '',
                   customer_no: str = '', cpty_account: str = '',
                   cpty_name: str = '', memo_date: str = ''):
        self._current_search = dict(
            keyword=keyword, po_account=po_account,
            customer_no=customer_no, cpty_account=cpty_account,
            cpty_name=cpty_name, memo_date=memo_date
        )
        # 에디터 내 텍스트 하이라이트
        if keyword:
            count = self._editor.highlight_search(keyword)
            self._set_status(f"검색 '{keyword}': {count}건")
        elif any([po_account, customer_no, cpty_account, cpty_name]):
            # 계좌번호/이름 등으로 검색 시 DB 블록 검색
            results = self.db.search_blocks(**self._current_search)
            if results:
                # 검색어를 본문에서 하이라이트하고 첫 결과로 스크롤
                term = po_account or cpty_account or customer_no or cpty_name
                count = self._editor.highlight_search(term) if term else 0
                self._set_status(
                    f"DB 검색 {len(results)}건 · 본문 {count}건 하이라이트")
            else:
                self._editor.clear_search_highlight()
                self._set_status("검색 결과 없음")
        else:
            self._editor.clear_search_highlight()
            self._set_status("검색 초기화")

    # ──────────────────────────────
    # 포스트잇
    # ──────────────────────────────
    def _open_sticky_notes(self):
        self.sticky_mgr.open_manager_dialog(self._find_root())

    def _find_root(self):
        w = self
        while w.master:
            w = w.master
        return w

    # ──────────────────────────────
    # 그래프 뷰
    # ──────────────────────────────
    def _open_graph(self):
        if self._graph_win and self._graph_win.winfo_exists():
            self._graph_win.lift()
            return
        self._save_memo()
        from src.gui.graph_view import KnowledgeGraphView
        self._graph_win = KnowledgeGraphView(
            self._find_root(),
            self.db,
            on_node_click=self._on_graph_node_click
        )

    def _on_graph_node_click(self, block_id: int):
        """그래프 노드 클릭 → 해당 블록으로 에디터 이동"""
        if block_id in self._block_ids:
            self._on_block_click(self._block_ids.index(block_id))

    # ──────────────────────────────
    # 설정
    # ──────────────────────────────
    def _open_settings(self):
        SettingsDialog(self._find_root(), self.db, on_saved=self._apply_settings)

    def _apply_settings(self):
        """설정 저장 후 폰트·자동저장 주기를 즉시 반영"""
        self._editor.reload_font_from_db()
        self._schedule_auto_save()

    # ──────────────────────────────
    # 상태 바
    # ──────────────────────────────
    def _set_status(self, msg: str):
        self._status_lbl.configure(text=msg)


class SettingsDialog(ctk.CTkToplevel):
    """간단 설정 다이얼로그"""

    def __init__(self, parent, db: LiteDatabase, on_saved: Optional[callable] = None):
        super().__init__(parent)
        self.db = db
        self._on_saved = on_saved
        self.title("⚙ 설정")
        self.geometry("420x320")
        self.transient(parent)
        self._build()
        self.protocol("WM_DELETE_WINDOW", self._close)
        # 창이 화면에 그려진 뒤 모달 grab 설정 (조기 grab_set은 불안정)
        self.after(120, self._safe_grab)

    def _safe_grab(self):
        try:
            if self.winfo_exists():
                self.grab_set()
        except Exception:
            pass

    def _close(self):
        try:
            self.grab_release()
        except Exception:
            pass
        self.destroy()

    def _build(self):
        f = ctk.CTkScrollableFrame(self, fg_color="transparent")
        f.pack(fill="both", expand=True, padx=16, pady=16)

        ctk.CTkLabel(f, text="⚙ 설정",
                     font=ctk.CTkFont(size=15, weight="bold")).pack(anchor="w", pady=(0, 12))

        # 테마
        row = ctk.CTkFrame(f, fg_color="transparent")
        row.pack(fill="x", pady=4)
        ctk.CTkLabel(row, text="테마:", width=100, anchor="w").pack(side="left")
        self._theme = ctk.CTkComboBox(
            row, values=["System", "Dark", "Light"],
            width=150, command=self._on_theme_change
        )
        self._theme.set(self.db.get_setting('theme', 'System'))
        self._theme.pack(side="left")

        # 폰트 크기
        row2 = ctk.CTkFrame(f, fg_color="transparent")
        row2.pack(fill="x", pady=4)
        ctk.CTkLabel(row2, text="기본 폰트 크기:", width=130, anchor="w").pack(side="left")
        self._fsize = ctk.CTkComboBox(
            row2, values=["10", "11", "12", "13", "14", "15", "16"],
            width=80
        )
        self._fsize.set(self.db.get_setting('font_size', '13'))
        self._fsize.pack(side="left")

        # 자동 저장 주기
        row3 = ctk.CTkFrame(f, fg_color="transparent")
        row3.pack(fill="x", pady=4)
        ctk.CTkLabel(row3, text="자동 저장 주기(초):", width=140, anchor="w").pack(side="left")
        self._autosave = ctk.CTkEntry(row3, width=80)
        self._autosave.insert(0, self.db.get_setting('autosave_sec', '5'))
        self._autosave.pack(side="left")

        ctk.CTkLabel(
            f,
            text="─" * 50,
            text_color="gray60"
        ).pack(fill="x", pady=8)

        # 정보
        ctk.CTkLabel(f,
                     text="FDS LITE 메모  v1.0\n자유메모 기반 경량 조사 메모 프로그램",
                     text_color="gray50",
                     font=ctk.CTkFont(size=10),
                     justify="left").pack(anchor="w")

        # 버튼
        btn_f = ctk.CTkFrame(self, fg_color="transparent")
        btn_f.pack(fill="x", padx=16, pady=8)
        ctk.CTkButton(btn_f, text="저장", width=80,
                      fg_color="#2979FF",
                      command=self._save).pack(side="right", padx=4)
        ctk.CTkButton(btn_f, text="닫기", width=80,
                      fg_color=("gray65", "gray35"),
                      command=self._close).pack(side="right", padx=4)

    def _on_theme_change(self, mode: str):
        ctk.set_appearance_mode(mode)
        self.db.set_setting('theme', mode)

    def _save(self):
        self.db.set_setting('font_size', self._fsize.get())
        self.db.set_setting('autosave_sec', self._autosave.get())
        self.db.set_setting('theme', self._theme.get())
        # grab 해제 후 창을 먼저 닫아, 콜백 오류가 메인 창을 막지 않도록 함
        self._close()
        if self._on_saved:
            try:
                self._on_saved()
            except Exception:
                pass
