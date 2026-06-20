# -*- coding: utf-8 -*-
"""
FDS LITE 메모 - 고도화 리치텍스트 에디터
기존 RichTextEditor 기반에 블록 구분, Obsidian 링크, 향상된 자동완성 추가
"""

import re
import json
import tkinter as tk
from datetime import datetime
from typing import Callable, Optional

import customtkinter as ctk

from src.utils.autocomplete import (
    DEFAULT_FONT, ALL_ABBR, BANK_ABBR, FORMAT_RULES,
    format_amount, detect_po_account, detect_accounts,
    format_bank_account, get_all_suggestions,
)

# ──────────────────────────────────────────────────
# 블록 구분선 마커 패턴
# ──────────────────────────────────────────────────
BLOCK_SEP_PATTERN = re.compile(
    r'^══+\s+\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}.*══+$', re.MULTILINE
)
# Obsidian 링크 패턴
WIKI_LINK_PATTERN = re.compile(r'\[\[([^\[\]]+)\]\]')


class SuggestionPopup(ctk.CTkToplevel):
    """자동완성 후보 팝업"""

    def __init__(self, editor_widget: tk.Text, suggestions: list[tuple],
                 on_select: Callable, parent_window):
        super().__init__(parent_window)
        self._editor = editor_widget
        self.on_select = on_select
        self.suggestions = suggestions
        self.overrideredirect(True)
        self.attributes("-topmost", True)

        frame = ctk.CTkFrame(self, fg_color=("gray95", "gray15"),
                             corner_radius=6, border_width=1,
                             border_color=("gray70", "gray40"))
        frame.pack(fill="both", expand=True, padx=1, pady=1)

        self._buttons: list[ctk.CTkButton] = []
        self._idx = -1
        self._user_navigated = False

        for abbr, full in suggestions[:8]:
            label = f"{abbr}  →  {full}"
            btn = ctk.CTkButton(
                frame, text=label, anchor="w",
                fg_color="transparent",
                text_color=("gray15", "gray90"),
                hover_color=("gray80", "gray30"),
                height=28, corner_radius=0,
                command=lambda v=full: self._pick(v)
            )
            btn.pack(fill="x", padx=2, pady=1)
            self._buttons.append(btn)

        self._bind_id = editor_widget.bind("<Key>", self._on_key, add="+")
        self.bind("<FocusOut>", lambda _: self.safe_destroy())

    def _on_key(self, event):
        if event.keysym == "Down":
            self._move(1)
            return "break"
        if event.keysym == "Up":
            self._move(-1)
            return "break"
        if event.keysym == "Tab":
            target = self.suggestions[max(0, self._idx)][1]
            self._pick(target)
            return "break"
        if event.keysym == "Return":
            if self._user_navigated and self._idx >= 0:
                self._pick(self.suggestions[self._idx][1])
                return "break"
            self.safe_destroy()
            return None
        if event.keysym == "Escape":
            self.safe_destroy()
            return "break"
        return None

    def _move(self, delta: int):
        if not self._buttons:
            return
        if self._idx >= 0:
            self._buttons[self._idx].configure(fg_color="transparent")
        self._idx = (self._idx + delta) % len(self._buttons)
        self._buttons[self._idx].configure(fg_color=("gray80", "gray30"))
        self._user_navigated = True

    def _pick(self, value: str):
        self.on_select(value)
        self.safe_destroy()

    def safe_destroy(self):
        try:
            self._editor.unbind("<Key>", self._bind_id)
        except Exception:
            pass
        try:
            if self.winfo_exists():
                self.destroy()
        except Exception:
            pass


class ColorPickerPopup(ctk.CTkToplevel):
    """컬러 피커 팝업 (간단 팔레트)"""

    PALETTE = [
        "#000000", "#D50000", "#E65100", "#F9A825", "#0277BD", "#2E7D32",
        "#4A148C", "#880E4F", "#006064", "#212121", "#37474F", "#BF360C",
        "#FF1744", "#FF6D00", "#FFD600", "#00B0FF", "#00E676", "#D500F9",
        "#FF4081", "#FFFFFF", "#FF8A80", "#FFD180", "#CCFF90", "#80D8FF",
        "#EA80FC", "#FF6E40", "#FFFF8D", "#CCFF90", "#84FFFF", "#B9F6CA",
        "#CFD8DC", "#ECEFF1", "#F5F5F5", "#FAFAFA",
    ]
    COLS = 8

    def __init__(self, parent, on_select: Callable):
        super().__init__(parent)
        self.on_select = on_select
        self.overrideredirect(True)
        self.attributes("-topmost", True)

        outer = ctk.CTkFrame(self, corner_radius=8, border_width=1,
                             fg_color=("gray92", "gray18"),
                             border_color=("gray70", "gray40"))
        outer.pack(fill="both", expand=True, padx=1, pady=1)
        ctk.CTkLabel(outer, text="글자 색상", font=ctk.CTkFont(size=11),
                     text_color=("gray40", "gray70")).pack(anchor="w", padx=8, pady=(6, 2))

        grid = ctk.CTkFrame(outer, fg_color="transparent")
        grid.pack(padx=6, pady=(0, 6))
        for i, hex_val in enumerate(self.PALETTE):
            r, c = divmod(i, self.COLS)
            sw = tk.Frame(grid, bg=hex_val, width=22, height=22,
                          bd=1, relief="solid", cursor="hand2")
            sw.grid(row=r, column=c, padx=1, pady=1)
            sw.bind("<Button-1>", lambda e, h=hex_val: self._pick(h))

        self.bind("<Escape>", lambda _: self.destroy())
        self.after(10, self.focus_force)

    def _pick(self, color: str):
        self.on_select(color)
        self.destroy()


class LiteRichTextEditor(ctk.CTkFrame):
    """
    FDS LITE 핵심 에디터 컴포넌트

    기능:
    - B/I/U, 색상, 폰트 서식
    - 금융기관·업무용어 자동완성 (팝업 목록, ESC로 off)
    - 금액 자동 포맷 (10000000원 → 1,000,000원)
    - 키워드 자동 색상 (사기피해→빨강, 사기의심→주황 등)
    - 우체국 계좌번호 자동 인식 및 하이라이트
    - [[링크]] Obsidian 스타일 위키링크
    - Alt+Enter: 케이스 블록 구분선 삽입
    - Ctrl+S: 저장, Ctrl+F: 내부 검색
    """

    def __init__(self, parent, db=None, height: int = 400,
                 on_block_insert: Optional[Callable] = None,
                 on_link_click: Optional[Callable] = None,
                 **kwargs):
        super().__init__(parent, **kwargs)
        self.db = db
        self._on_block_insert = on_block_insert
        self._on_link_click = on_link_click
        self._autocomplete_on = True
        self._suggestion_popup: Optional[SuggestionPopup] = None
        self._format_timer = None
        self._highlight_timer = None
        self.configure(fg_color="transparent")
        self.grid_columnconfigure(0, weight=1)
        self.grid_rowconfigure(1, weight=1)

        self._init_font()
        self._build_toolbar()
        self._build_editor(height)
        self._define_tags()
        self._bind_events()

    # ──────────────────────────────
    # 초기화 헬퍼
    # ──────────────────────────────
    def _init_font(self):
        self._font_family = DEFAULT_FONT
        self._font_size = 13
        if self.db:
            try:
                self._font_family = self.db.get_setting('font_family', DEFAULT_FONT)
                self._font_size = int(self.db.get_setting('font_size', '13'))
            except Exception:
                pass

    def _build_toolbar(self):
        tb = ctk.CTkFrame(self, height=38,
                          fg_color=("gray88", "gray20"),
                          corner_radius=0)
        tb.grid(row=0, column=0, sticky="ew")
        self._toolbar = tb
        col = [0]

        def btn(text, cmd, width=32, **kw):
            b = ctk.CTkButton(tb, text=text, command=cmd,
                              width=width, height=28, corner_radius=4, **kw)
            b.grid(row=0, column=col[0], padx=2, pady=5)
            col[0] += 1
            return b

        def sep():
            f = ctk.CTkFrame(tb, width=1, fg_color=("gray65", "gray45"))
            f.grid(row=0, column=col[0], padx=3, pady=6, sticky="ns")
            col[0] += 1

        btn("B", lambda: self._toggle_tag("bold"),
            font=ctk.CTkFont(weight="bold"))
        btn("I", lambda: self._toggle_tag("italic"),
            font=ctk.CTkFont(slant="italic"))
        btn("U", lambda: self._toggle_tag("underline"))
        btn("🎨", self._open_color_picker, width=36)
        sep()

        font_families = [DEFAULT_FONT, "나눔고딕", "굴림", "돋움", "바탕",
                         "Arial", "Consolas", "Courier New"]
        self._font_combo = ctk.CTkComboBox(
            tb, values=font_families, width=130, height=28,
            command=self._on_font_family_change)
        self._font_combo.set(self._font_family)
        self._font_combo.grid(row=0, column=col[0], padx=3, pady=5)
        col[0] += 1

        self._size_combo = ctk.CTkComboBox(
            tb, values=["10", "11", "12", "13", "14", "16", "18", "20", "24"],
            width=70, height=28, command=self._on_font_size_change)
        self._size_combo.set(str(self._font_size))
        self._size_combo.grid(row=0, column=col[0], padx=3, pady=5)
        col[0] += 1

        sep()
        # 자동완성 토글 버튼
        self._ac_btn = btn("자동완성 ON", self._toggle_autocomplete,
                           width=100, fg_color=("#00897B", "#004D40"))

    def _build_editor(self, height: int):
        ef = ctk.CTkFrame(self, fg_color=("white", "#1E1E2E"), corner_radius=0)
        ef.grid(row=1, column=0, sticky="nsew")
        ef.grid_columnconfigure(0, weight=1)
        ef.grid_rowconfigure(0, weight=1)

        is_dark = ctk.get_appearance_mode() == "Dark"
        self.editor = tk.Text(
            ef,
            font=(self._font_family, self._font_size),
            bg="#1E1E2E" if is_dark else "#FFFFFF",
            fg="#F0F0F0" if is_dark else "#1A1A1A",
            insertbackground="white" if is_dark else "black",
            selectbackground="#2979FF",
            selectforeground="white",
            undo=True, wrap=tk.WORD,
            padx=16, pady=14,
            borderwidth=0, relief="flat",
            spacing3=2,
        )
        sb = tk.Scrollbar(ef, command=self.editor.yview, width=10)
        self.editor.configure(yscrollcommand=sb.set)
        self.editor.grid(row=0, column=0, sticky="nsew")
        sb.grid(row=0, column=1, sticky="ns")

    def _define_tags(self):
        fam, sz = self._font_family, self._font_size
        is_dark = ctk.get_appearance_mode() == "Dark"

        self.editor.tag_configure("bold",      font=(fam, sz, "bold"))
        self.editor.tag_configure("italic",    font=(fam, sz, "italic"))
        self.editor.tag_configure("underline", underline=True)

        # 키워드 색상 태그
        self.editor.tag_configure("kw_red",    foreground="#FF1744", font=(fam, sz, "bold"))
        self.editor.tag_configure("kw_orange", foreground="#FF6D00", font=(fam, sz, "bold"))
        self.editor.tag_configure("kw_amber",  foreground="#FFD600", font=(fam, sz, "bold"))
        self.editor.tag_configure("kw_sky",    foreground="#00B0FF", font=(fam, sz, "bold"))
        self.editor.tag_configure("kw_blue",   foreground="#2979FF", font=(fam, sz, "bold"))
        self.editor.tag_configure("kw_green",  foreground="#00E676", font=(fam, sz, "bold"))

        # 계좌번호 하이라이트
        self.editor.tag_configure(
            "po_account",
            foreground="#00E5FF",
            font=(fam, sz, "bold"),
            underline=True
        )

        # Obsidian 위키링크
        self.editor.tag_configure(
            "wiki_link",
            foreground="#82AAFF",
            underline=True,
            font=(fam, sz),
        )
        self.editor.tag_bind("wiki_link", "<Button-1>", self._on_wiki_link_click)
        self.editor.tag_bind("wiki_link", "<Enter>",
                             lambda e: self.editor.configure(cursor="hand2"))
        self.editor.tag_bind("wiki_link", "<Leave>",
                             lambda e: self.editor.configure(cursor=""))

        # 블록 구분선
        self.editor.tag_configure(
            "block_sep",
            foreground="#546E7A",
            font=(fam, sz - 1, "italic"),
            justify="center",
            spacing1=8, spacing3=8,
        )

        # 텍스트 내 검색 하이라이트
        self.editor.tag_configure(
            "find_hl",
            background="#FFD600",
            foreground="black"
        )

    def _bind_events(self):
        ed = self.editor
        ed.bind("<KeyPress>",    self._on_key_press)
        ed.bind("<KeyRelease>",  self._on_key_release)
        ed.bind("<<Paste>>",     self._on_paste)

        # Ctrl+B/I/U
        ed.bind("<Control-b>", lambda e: self._toggle_tag("bold") or "break")
        ed.bind("<Control-i>", lambda e: self._toggle_tag("italic") or "break")
        ed.bind("<Control-u>", lambda e: self._toggle_tag("underline") or "break")
        # Ctrl+S: 외부 저장 콜백 (메인 윈도우에서 바인딩)
        # Ctrl+F: 내부 검색 (메인 윈도우에서 처리)
        # Alt+Enter: 케이스 블록 구분선
        ed.bind("<Alt-Return>", self._insert_block_separator)

    # ──────────────────────────────
    # 키 이벤트
    # ──────────────────────────────
    def _on_key_press(self, event):
        # 괄호 자동 닫기
        pairs = {'[': ']', '(': ')', '{': '}', '"': '"'}
        if event.char in pairs and event.keysym not in ('bracketleft',):
            # [ 는 Obsidian 링크 처리를 위해 별도 처리
            pass
        if event.char == '[':
            # 두 번 연속 [ → [[ 자동 닫기
            pos = self.editor.index(tk.INSERT)
            line = self.editor.get(f"{pos.split('.')[0]}.0", pos)
            if line.endswith('['):
                self.editor.insert(tk.INSERT, '[[]]')
                self.editor.mark_set(tk.INSERT, f"{pos}+2c")
                return "break"
        return None

    def _on_key_release(self, event):
        nav = ("Escape", "Up", "Down", "Left", "Right",
               "Tab", "Shift_L", "Shift_R",
               "Control_L", "Control_R", "Alt_L", "Alt_R",
               "Alt_Return")
        if event.keysym in nav:
            if event.keysym == "Escape":
                self._dismiss_suggestion()
                self._toggle_autocomplete_off()
            return

        if event.keysym in ("space", "Return"):
            self._handle_space_complete()

        # 포맷 타이머 (500ms 후 적용)
        if self._format_timer:
            self.after_cancel(self._format_timer)
        self._format_timer = self.after(400, self._apply_all_formats)

        # 자동완성 팝업
        if self._autocomplete_on:
            self._check_suggestions()

    def _on_paste(self, event):
        try:
            text = self.editor.clipboard_get()
        except Exception:
            return None
        try:
            self.editor.delete(tk.SEL_FIRST, tk.SEL_LAST)
        except Exception:
            pass
        self.editor.insert(tk.INSERT, text)
        self.after(100, self._apply_all_formats)
        return "break"

    # ──────────────────────────────
    # Alt+Enter: 블록 구분선
    # ──────────────────────────────
    def _insert_block_separator(self, event=None):
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        sep = f"\n{self._build_separator_line(now)}\n\n"
        self.editor.insert(tk.INSERT, sep)
        # 구분선 태그 적용 (정규식 기반 재태깅 재사용)
        self._apply_block_sep_tags()
        if self._on_block_insert:
            self._on_block_insert()
        return "break"

    def _build_separator_line(self, now: str) -> str:
        """편집창 폭을 채우도록 ═ 길이를 동적 계산한 구분선 생성"""
        import tkinter.font as tkfont
        mid = f"  {now}  "
        side = 30  # 폭 측정 실패 시 기본값
        try:
            self.editor.update_idletasks()
            fnt = tkfont.Font(root=self.editor, font=self.editor.cget("font"))
            avail = self.editor.winfo_width() - 40  # 좌우 여백 여유
            bar_px = fnt.measure("═")
            mid_px = fnt.measure(mid)
            if avail > 0 and bar_px > 0:
                bars_total = int((avail - mid_px) / bar_px)
                side = max(4, bars_total // 2)
        except Exception:
            pass
        bar = "═" * side
        return f"{bar}{mid}{bar}"

    # ──────────────────────────────
    # Space/Enter 자동완성
    # ──────────────────────────────
    def _handle_space_complete(self):
        pos = self.editor.index(tk.INSERT)
        line_num = pos.split('.')[0]
        line_to_cursor = self.editor.get(f"{line_num}.0", tk.INSERT).rstrip()
        m = re.search(r'([^\s]+)$', line_to_cursor)
        if not m:
            return
        word = m.group(1)
        start_col = m.start(1)
        end_col = m.end(1)
        start_idx = f"{line_num}.{start_col}"
        end_idx = f"{line_num}.{end_col}"

        # 금액 포맷 ('원'이 붙은 경우만)
        formatted = format_amount(word)
        if formatted and formatted != word:
            self.editor.delete(start_idx, end_idx)
            self.editor.insert(start_idx, formatted)
            return

        # 은행 계좌번호 자동 하이픈: 앞 단어가 은행명이고 현재 단어가 숫자열일 때
        if word.isdigit():
            tokens = line_to_cursor.split()
            if len(tokens) >= 2:
                acct = format_bank_account(tokens[-2], word)
                if acct and acct != word:
                    self.editor.delete(start_idx, end_idx)
                    self.editor.insert(start_idx, acct)
                    return

        # 약어 직접 매칭 (단일 결과)
        target = word.rstrip('은행')
        if word in ALL_ABBR:
            self.editor.delete(start_idx, end_idx)
            self.editor.insert(start_idx, ALL_ABBR[word])
            return

    # ──────────────────────────────
    # 자동완성 팝업
    # ──────────────────────────────
    def _check_suggestions(self):
        if not self._autocomplete_on:
            return
        pos = self.editor.index(tk.INSERT)
        line = self.editor.get(f"{pos.split('.')[0]}.0", pos)
        m = re.search(r'([^\s\[\]]+)$', line)
        if not m:
            self._dismiss_suggestion()
            return
        word = m.group(1)
        if len(word) < 1:
            self._dismiss_suggestion()
            return
        suggestions = get_all_suggestions(word)
        if not suggestions:
            self._dismiss_suggestion()
            return

        self._dismiss_suggestion()
        bbox = self.editor.bbox(tk.INSERT)
        if not bbox:
            return
        x, y, w, h = bbox
        rx = self.editor.winfo_rootx() + x
        ry = self.editor.winfo_rooty() + y + h + 2
        top = self._find_toplevel()
        self._suggestion_popup = SuggestionPopup(
            self.editor, suggestions, self._apply_suggestion, top
        )
        self._suggestion_popup.geometry(f"+{rx}+{ry}")

    def _apply_suggestion(self, value: str):
        pos = self.editor.index(tk.INSERT)
        line = self.editor.get(f"{pos.split('.')[0]}.0", pos)
        m = re.search(r'([^\s\[\]]+)$', line)
        if m:
            start = f"{pos.split('.')[0]}.{m.start(1)}"
            self.editor.delete(start, tk.INSERT)
            self.editor.insert(tk.INSERT, value)
        self._dismiss_suggestion()

    def _dismiss_suggestion(self):
        if self._suggestion_popup:
            self._suggestion_popup.safe_destroy()
            self._suggestion_popup = None

    def _toggle_autocomplete(self):
        self._autocomplete_on = not self._autocomplete_on
        if self._autocomplete_on:
            self._ac_btn.configure(
                text="자동완성 ON", fg_color=("#00897B", "#004D40"))
        else:
            self._dismiss_suggestion()
            self._ac_btn.configure(
                text="자동완성 OFF", fg_color=("gray60", "gray40"))

    def _toggle_autocomplete_off(self):
        if self._autocomplete_on:
            self._autocomplete_on = False
            self._ac_btn.configure(
                text="자동완성 OFF", fg_color=("gray60", "gray40"))

    # ──────────────────────────────
    # 서식 적용
    # ──────────────────────────────
    def _apply_all_formats(self):
        self._apply_keyword_formats()
        self._apply_account_highlights()
        self._apply_wiki_links()
        self._apply_block_sep_tags()

    def _apply_keyword_formats(self):
        text = self.editor.get("1.0", tk.END)
        kw_tags = ["kw_red", "kw_orange", "kw_amber", "kw_sky",
                   "kw_blue", "kw_green"]
        for tag in kw_tags:
            self.editor.tag_remove(tag, "1.0", tk.END)
        for pattern, tag in FORMAT_RULES:
            for m in pattern.finditer(text):
                self.editor.tag_add(
                    tag,
                    f"1.0+{m.start()}c",
                    f"1.0+{m.end()}c"
                )

    def _apply_account_highlights(self):
        self.editor.tag_remove("po_account", "1.0", tk.END)
        text = self.editor.get("1.0", tk.END)
        # 우체국 + 타행 하이픈 계좌번호 모두 하이라이트
        for start, end in detect_accounts(text):
            self.editor.tag_add(
                "po_account",
                f"1.0+{start}c",
                f"1.0+{end}c"
            )

    def _apply_wiki_links(self):
        self.editor.tag_remove("wiki_link", "1.0", tk.END)
        text = self.editor.get("1.0", tk.END)
        for m in WIKI_LINK_PATTERN.finditer(text):
            self.editor.tag_add(
                "wiki_link",
                f"1.0+{m.start()}c",
                f"1.0+{m.end()}c"
            )

    def _apply_block_sep_tags(self):
        self.editor.tag_remove("block_sep", "1.0", tk.END)
        text = self.editor.get("1.0", tk.END)
        for m in BLOCK_SEP_PATTERN.finditer(text):
            self.editor.tag_add(
                "block_sep",
                f"1.0+{m.start()}c",
                f"1.0+{m.end()}c"
            )

    # ──────────────────────────────
    # Wiki 링크 클릭
    # ──────────────────────────────
    def _on_wiki_link_click(self, event):
        idx = self.editor.index(f"@{event.x},{event.y}")
        # 현재 위치의 wiki_link 범위 찾기
        ranges = self.editor.tag_ranges("wiki_link")
        for i in range(0, len(ranges), 2):
            s, e = ranges[i], ranges[i + 1]
            if self.editor.compare(s, "<=", idx) and self.editor.compare(idx, "<=", e):
                text = self.editor.get(s, e)
                keyword = text.strip("[]")
                if self._on_link_click:
                    self._on_link_click(keyword)
                break

    # ──────────────────────────────
    # 서식 버튼 핸들러
    # ──────────────────────────────
    def _toggle_tag(self, tag: str):
        try:
            sel = self.editor.tag_ranges(tk.SEL)
            if not sel:
                return
            s, e = sel[0], sel[1]
            if tag in self.editor.tag_names(s):
                self.editor.tag_remove(tag, s, e)
            else:
                self.editor.tag_add(tag, s, e)
        except Exception:
            pass

    def _open_color_picker(self):
        x = self._toolbar.winfo_rootx()
        y = self._toolbar.winfo_rooty() + 40
        top = self._find_toplevel()
        picker = ColorPickerPopup(top, self._apply_color)
        picker.geometry(f"+{x}+{y}")

    def _apply_color(self, color: str):
        tag = f"clr_{color.replace('#', '')}"
        self.editor.tag_configure(tag, foreground=color)
        self._toggle_tag(tag)

    def _on_font_family_change(self, family: str):
        self._font_family = family
        self.editor.configure(font=(family, self._font_size))
        self._define_tags()
        if self.db:
            self.db.set_setting('font_family', family)

    def _on_font_size_change(self, size: str):
        self._font_size = int(size)
        self.editor.configure(font=(self._font_family, self._font_size))
        self._define_tags()
        if self.db:
            self.db.set_setting('font_size', size)

    def reload_font_from_db(self):
        """설정 변경 후 DB의 폰트 설정을 에디터에 즉시 반영"""
        if not self.db:
            return
        try:
            self._font_family = self.db.get_setting('font_family', DEFAULT_FONT)
            self._font_size = int(self.db.get_setting('font_size', '13'))
        except Exception:
            return
        self.editor.configure(font=(self._font_family, self._font_size))
        self._define_tags()
        self._font_combo.set(self._font_family)
        self._size_combo.set(str(self._font_size))

    # ──────────────────────────────
    # 내부 검색
    # ──────────────────────────────
    def highlight_search(self, keyword: str) -> int:
        self.editor.tag_remove("find_hl", "1.0", tk.END)
        if not keyword:
            return 0
        count = 0
        start = "1.0"
        while True:
            pos = self.editor.search(keyword, start, nocase=True, stopindex=tk.END)
            if not pos:
                break
            end = f"{pos}+{len(keyword)}c"
            self.editor.tag_add("find_hl", pos, end)
            start = end
            count += 1
        if count:
            # 첫 번째 결과로 스크롤
            first = self.editor.tag_ranges("find_hl")
            if first:
                self.editor.see(first[0])
        return count

    def clear_search_highlight(self):
        self.editor.tag_remove("find_hl", "1.0", tk.END)

    # ──────────────────────────────
    # 블록 파싱
    # ──────────────────────────────
    def get_blocks(self) -> list[dict]:
        """현재 에디터 내용을 블록(케이스) 단위로 파싱"""
        full_text = self.editor.get("1.0", tk.END)
        parts = BLOCK_SEP_PATTERN.split(full_text)
        separators = BLOCK_SEP_PATTERN.findall(full_text)

        blocks = []
        for i, part in enumerate(parts):
            stripped = part.strip()
            if not stripped:
                continue
            # 첫 줄을 제목으로
            lines = stripped.split('\n')
            title = lines[0].strip()[:60] if lines else ''
            # 날짜 추출 (구분선 기준)
            if i > 0 and i - 1 < len(separators):
                m = re.search(r'(\d{4}-\d{2}-\d{2})', separators[i - 1])
                date_str = m.group(1) if m else datetime.now().strftime('%Y-%m-%d')
            else:
                date_str = datetime.now().strftime('%Y-%m-%d')

            # 계좌번호 추출
            from src.utils.autocomplete import detect_po_account
            accounts = detect_po_account(stripped)
            po_account = accounts[0]['raw'] if accounts else ''

            # [[링크]] 추출
            links = WIKI_LINK_PATTERN.findall(stripped)

            blocks.append({
                'index': i,
                'title': title,
                'content': stripped,
                'memo_date': date_str,
                'po_account': po_account,
                'links': links,
            })
        return blocks

    def jump_to_block(self, block_index: int):
        """특정 블록(인덱스)으로 에디터 스크롤"""
        full_text = self.editor.get("1.0", tk.END)
        parts = BLOCK_SEP_PATTERN.split(full_text)
        separators = BLOCK_SEP_PATTERN.findall(full_text)

        char_pos = 0
        for i, part in enumerate(parts):
            if i == block_index:
                self.editor.see(f"1.0+{char_pos}c")
                self.editor.mark_set(tk.INSERT, f"1.0+{char_pos}c")
                self.editor.focus_set()
                return
            char_pos += len(part)
            if i < len(separators):
                char_pos += len(separators[i])

    # ──────────────────────────────
    # 콘텐츠 직렬화 (JSON)
    # ──────────────────────────────
    def get_content(self) -> str:
        """에디터 내용 + 태그 정보를 JSON 문자열로 반환"""
        text = self.editor.get("1.0", tk.END).rstrip('\n')
        tags_info = []
        save_tags = ["bold", "italic", "underline",
                     "kw_red", "kw_orange", "kw_amber", "kw_sky",
                     "kw_blue", "kw_green"]
        # color 태그 수집
        for tname in self.editor.tag_names():
            if tname.startswith("clr_") and tname not in save_tags:
                save_tags.append(tname)

        for tag in save_tags:
            ranges = self.editor.tag_ranges(tag)
            for i in range(0, len(ranges), 2):
                tags_info.append({
                    "tag": tag,
                    "start": str(ranges[i]),
                    "end": str(ranges[i + 1])
                })
        return json.dumps({"text": text, "tags": tags_info}, ensure_ascii=False)

    def set_content(self, serialized: str):
        """JSON 직렬화된 콘텐츠를 에디터에 로드"""
        self.editor.delete("1.0", tk.END)
        if not serialized:
            return
        try:
            data = json.loads(serialized)
            text = data.get("text", "")
            self.editor.insert("1.0", text)
            for t_info in data.get("tags", []):
                tag = t_info.get("tag", "")
                try:
                    if tag.startswith("clr_"):
                        color = "#" + tag[4:]
                        self.editor.tag_configure(tag, foreground=color)
                    self.editor.tag_add(tag, t_info["start"], t_info["end"])
                except Exception:
                    pass
        except (json.JSONDecodeError, KeyError):
            # plain text fallback
            self.editor.insert("1.0", serialized)
        self.after(100, self._apply_all_formats)

    def get_plain_text(self) -> str:
        return self.editor.get("1.0", tk.END).rstrip('\n')

    # ──────────────────────────────
    # 유틸
    # ──────────────────────────────
    def _find_toplevel(self):
        """현재 위젯의 최상위 Toplevel/Tk 반환"""
        w = self
        while w.master:
            w = w.master
        return w
