# -*- coding: utf-8 -*-
"""FDS LITE - 포스트잇(Sticky Notes) 기능"""

import tkinter as tk
from datetime import datetime
from typing import Callable, Optional

import customtkinter as ctk

from src.utils.autocomplete import DEFAULT_FONT

NOTE_COLORS = {
    '노란색': '#FFEB3B',
    '하늘색': '#B3E5FC',
    '분홍색': '#F8BBD0',
    '초록색': '#C8E6C9',
    '주황색': '#FFE0B2',
    '보라색': '#E1BEE7',
    '흰색':   '#FAFAFA',
    '빨간색': '#FFCDD2',
}

COLOR_TEXT = {
    '#FFEB3B': '#5D4037',
    '#B3E5FC': '#01579B',
    '#F8BBD0': '#880E4F',
    '#C8E6C9': '#1B5E20',
    '#FFE0B2': '#E65100',
    '#E1BEE7': '#4A148C',
    '#FAFAFA': '#212121',
    '#FFCDD2': '#B71C1C',
}


class StickyNote(tk.Toplevel):
    """
    개별 포스트잇 창
    - 드래그 이동, 색상 변경, 자동 저장
    - 메모 블록 연결 가능
    """

    MIN_W, MIN_H = 180, 130

    def __init__(self, root, db, note_id: int, note_data: dict,
                 on_close: Optional[Callable] = None,
                 on_save: Optional[Callable] = None):
        super().__init__(root)
        self.db = db
        self.note_id = note_id
        self.note_data = note_data
        self._on_close = on_close
        self._on_save = on_save
        self._drag_x = 0
        self._drag_y = 0

        color = note_data.get('color', '#FFEB3B')
        text_color = COLOR_TEXT.get(color, '#212121')

        w = max(note_data.get('width', 220), self.MIN_W)
        h = max(note_data.get('height', 160), self.MIN_H)
        x = note_data.get('pos_x', 200)
        y = note_data.get('pos_y', 200)

        self.overrideredirect(True)
        self.geometry(f"{w}x{h}+{x}+{y}")
        self.configure(bg=color)
        self.attributes("-topmost", note_data.get('is_pinned', 0))
        self.minsize(self.MIN_W, self.MIN_H)
        self.resizable(True, True)

        self._color = color
        self._text_color = text_color
        self._build(color, text_color)

        content = note_data.get('content', '')
        if content:
            self.text_area.insert("1.0", content)

        self._auto_save_job = None
        self.text_area.bind("<KeyRelease>", self._schedule_save)
        self.protocol("WM_DELETE_WINDOW", self._on_destroy)

    def _build(self, color: str, text_color: str):
        # ── 헤더 (드래그 핸들 + 버튼) ──
        header = tk.Frame(self, bg=color, height=28)
        header.pack(fill="x", side="top")
        header.pack_propagate(False)

        # 드래그 바인딩
        header.bind("<ButtonPress-1>",   self._drag_start)
        header.bind("<B1-Motion>",        self._drag_motion)
        header.bind("<ButtonRelease-1>", self._drag_end)

        # 연결 블록 레이블
        linked_id = self.note_data.get('linked_block_id')
        link_text = f"📎 블록 #{linked_id}" if linked_id else "📝 포스트잇"
        self._link_lbl = tk.Label(
            header, text=link_text, bg=color,
            fg=text_color, font=(DEFAULT_FONT, 10, "bold"),
            anchor="w", padx=6
        )
        self._link_lbl.pack(side="left", fill="x", expand=True)
        self._link_lbl.bind("<ButtonPress-1>",   self._drag_start)
        self._link_lbl.bind("<B1-Motion>",        self._drag_motion)

        # 핀 버튼
        self._pin_btn = tk.Button(
            header, text="📌",
            bg=color, fg=text_color,
            bd=0, relief="flat", cursor="hand2",
            font=(DEFAULT_FONT, 11),
            command=self._toggle_pin
        )
        self._pin_btn.pack(side="right", padx=2)

        # 색상 버튼
        color_btn = tk.Button(
            header, text="🎨",
            bg=color, fg=text_color,
            bd=0, relief="flat", cursor="hand2",
            font=(DEFAULT_FONT, 11),
            command=self._show_color_menu
        )
        color_btn.pack(side="right", padx=2)

        # 닫기 버튼
        close_btn = tk.Button(
            header, text="✕",
            bg=color, fg=text_color,
            bd=0, relief="flat", cursor="hand2",
            font=(DEFAULT_FONT, 11, "bold"),
            command=self._on_destroy
        )
        close_btn.pack(side="right", padx=4)

        # ── 텍스트 영역 ──
        self.text_area = tk.Text(
            self,
            bg=color, fg=text_color,
            font=(DEFAULT_FONT, 12),
            insertbackground=text_color,
            wrap="word", bd=0, relief="flat",
            padx=8, pady=4, undo=True,
        )
        self.text_area.pack(fill="both", expand=True, padx=2, pady=(0, 4))

        # overrideredirect 창은 WM가 키보드 포커스를 자동으로 주지 않으므로
        # 클릭 시 명시적으로 포커스를 가져온다 (입력/붙여넣기 가능하게)
        for w in (self, header, self.text_area):
            w.bind("<Button-1>", self._take_focus, add="+")

        # 우클릭 편집 메뉴 + 클립보드 단축키
        self._build_context_menu()
        self.text_area.bind("<Button-3>", self._show_context_menu)
        self.text_area.bind("<Control-v>", lambda e: (self._paste(), "break")[1])
        self.text_area.bind("<Control-a>", self._select_all)

        # ── 리사이즈 핸들 ──
        resize = tk.Frame(self, bg=color, width=14, height=14, cursor="size_nw_se")
        resize.place(relx=1.0, rely=1.0, anchor="se")
        resize.bind("<ButtonPress-1>",   self._resize_start)
        resize.bind("<B1-Motion>",        self._resize_motion)

        self._resize_start_x = 0
        self._resize_start_y = 0
        self._resize_start_w = 0
        self._resize_start_h = 0

    # ── 드래그 ──
    def _drag_start(self, event):
        self._drag_x = event.x_root - self.winfo_x()
        self._drag_y = event.y_root - self.winfo_y()

    def _drag_motion(self, event):
        x = event.x_root - self._drag_x
        y = event.y_root - self._drag_y
        self.geometry(f"+{x}+{y}")

    def _drag_end(self, event):
        self._schedule_save()

    # ── 리사이즈 ──
    def _resize_start(self, event):
        self._resize_start_x = event.x_root
        self._resize_start_y = event.y_root
        self._resize_start_w = self.winfo_width()
        self._resize_start_h = self.winfo_height()

    def _resize_motion(self, event):
        dx = event.x_root - self._resize_start_x
        dy = event.y_root - self._resize_start_y
        new_w = max(self.MIN_W, self._resize_start_w + dx)
        new_h = max(self.MIN_H, self._resize_start_h + dy)
        self.geometry(f"{new_w}x{new_h}")

    # ── 핀 토글 ──
    def _toggle_pin(self):
        pinned = not bool(self.note_data.get('is_pinned', 0))
        self.note_data['is_pinned'] = int(pinned)
        self.attributes("-topmost", pinned)
        self._save_now()

    # ── 색상 변경 ──
    def _show_color_menu(self):
        menu = tk.Menu(self, tearoff=0)
        for name, hex_val in NOTE_COLORS.items():
            menu.add_command(
                label=f"  {name}",
                background=hex_val,
                command=lambda h=hex_val: self._change_color(h)
            )
        menu.post(self.winfo_pointerx(), self.winfo_pointery())

    def _change_color(self, color: str):
        text_color = COLOR_TEXT.get(color, '#212121')
        self._color = color
        self._text_color = text_color
        self.configure(bg=color)
        # 모든 자식 위젯 색상 업데이트
        for w in self.winfo_children():
            self._update_widget_color(w, color, text_color)
        self.note_data['color'] = color
        self._save_now()

    def _update_widget_color(self, widget, bg: str, fg: str):
        try:
            widget.configure(bg=bg, fg=fg)
        except Exception:
            pass
        try:
            widget.configure(background=bg, foreground=fg)
        except Exception:
            pass
        for child in widget.winfo_children():
            self._update_widget_color(child, bg, fg)

    # ── 저장 ──
    def _schedule_save(self, event=None):
        if self._auto_save_job:
            self.after_cancel(self._auto_save_job)
        self._auto_save_job = self.after(800, self._save_now)

    def _save_now(self):
        content = self.text_area.get("1.0", "end").rstrip('\n')
        self.note_data.update({
            'content':    content,
            'color':      self._color,
            'pos_x':      self.winfo_x(),
            'pos_y':      self.winfo_y(),
            'width':      self.winfo_width(),
            'height':     self.winfo_height(),
            'is_pinned':  self.note_data.get('is_pinned', 0),
        })
        if self.db:
            self.db.save_sticky_note(self.note_id, self.note_data)
        if self._on_save:
            self._on_save(self.note_id)

    def _on_destroy(self):
        self._save_now()
        if self._on_close:
            self._on_close(self.note_id)
        self.destroy()

    # ── 포커스 / 클립보드 편집 ──
    def _take_focus(self, event=None):
        try:
            self.focus_force()
            self.text_area.focus_set()
        except Exception:
            pass

    def _build_context_menu(self):
        m = tk.Menu(self, tearoff=0)
        m.add_command(label="잘라내기",
                      command=lambda: self.text_area.event_generate("<<Cut>>"))
        m.add_command(label="복사",
                      command=lambda: self.text_area.event_generate("<<Copy>>"))
        m.add_command(label="붙여넣기", command=self._paste)
        m.add_separator()
        m.add_command(label="전체 선택", command=self._select_all)
        self._ctx_menu = m

    def _show_context_menu(self, event):
        self.text_area.focus_set()
        try:
            self._ctx_menu.tk_popup(event.x_root, event.y_root)
        finally:
            self._ctx_menu.grab_release()

    def _paste(self):
        try:
            text = self.clipboard_get()
        except Exception:
            return
        try:
            self.text_area.delete("sel.first", "sel.last")
        except Exception:
            pass
        self.text_area.insert("insert", text)
        self._schedule_save()

    def _select_all(self, event=None):
        self.text_area.tag_add("sel", "1.0", "end-1c")
        return "break"


class StickyNoteManager:
    """
    포스트잇 매니저
    - 여러 StickyNote 창 관리
    - 새 포스트잇 생성
    - 블록 연결
    """

    def __init__(self, root, db):
        self.root = root
        self.db = db
        self._windows: dict[int, StickyNote] = {}
        # 메모장 '항상위'가 켜지면 포스트잇도 최상단으로 끌어올리기 위한 플래그
        self._force_topmost = False

    def set_all_topmost(self, topmost: bool):
        """모든 포스트잇을 최상단으로(또는 핀 상태로 복원). 메모장 항상위와 연동."""
        self._force_topmost = topmost
        for win in list(self._windows.values()):
            self._apply_topmost(win)

    def _apply_topmost(self, win: "StickyNote"):
        try:
            if self._force_topmost:
                win.attributes("-topmost", True)
                win.lift()
            else:
                # 개별 핀 상태로 복원
                win.attributes("-topmost", bool(win.note_data.get('is_pinned', 0)))
        except Exception:
            pass

    def restore_all(self):
        """DB에서 모든 포스트잇 복원"""
        notes = self.db.get_all_sticky_notes()
        for note in notes:
            nid = note['id']
            if nid not in self._windows:
                self._open_note(nid, note)

    def create_note(self, linked_block_id: int = None,
                    pos_x: int = 200, pos_y: int = 200) -> int:
        """새 포스트잇 생성"""
        nid = self.db.create_sticky_note(
            color='#FFEB3B',
            pos_x=pos_x, pos_y=pos_y,
            linked_block_id=linked_block_id
        )
        notes = self.db.get_all_sticky_notes()
        data = next((n for n in notes if n['id'] == nid), {})
        self._open_note(nid, data)
        return nid

    def _open_note(self, note_id: int, note_data: dict):
        if note_id in self._windows:
            try:
                self._windows[note_id].lift()
                return
            except Exception:
                pass
        win = StickyNote(
            self.root, self.db, note_id, dict(note_data),
            on_close=self._on_note_closed,
        )
        self._windows[note_id] = win
        # 메모장 항상위가 켜진 상태면 새 포스트잇도 최상단으로
        if self._force_topmost:
            self._apply_topmost(win)

    def _on_note_closed(self, note_id: int):
        self._windows.pop(note_id, None)

    def show_notes_for_block(self, block_id: int):
        """특정 블록에 연결된 포스트잇만 표시"""
        notes = self.db.get_sticky_notes_for_block(block_id)
        for note in notes:
            nid = note['id']
            if nid not in self._windows:
                self._open_note(nid, note)
            else:
                try:
                    self._windows[nid].lift()
                except Exception:
                    pass

    def open_manager_dialog(self, parent):
        """포스트잇 목록 관리 다이얼로그 (비모달: 열어둔 채 포스트잇 편집 가능)"""
        StickyNoteListDialog(parent, self.db, self)


class StickyNoteListDialog(ctk.CTkToplevel):
    """포스트잇 목록 관리 다이얼로그"""

    def __init__(self, parent, db, manager: StickyNoteManager):
        super().__init__(parent)
        self.db = db
        self.manager = manager
        self.title("🗒 포스트잇 관리")
        self.geometry("520x400")
        self.transient(parent)
        self._build()
        self._load()

    def _build(self):
        top = ctk.CTkFrame(self, fg_color="transparent")
        top.pack(fill="x", padx=12, pady=(12, 4))
        ctk.CTkLabel(top, text="📌 포스트잇 목록",
                     font=ctk.CTkFont(size=14, weight="bold")).pack(side="left")
        ctk.CTkButton(top, text="➕ 새 포스트잇",
                      width=120, height=30,
                      fg_color="#00897B",
                      command=self._new_note).pack(side="right")

        # 검색 바 (내용 실시간 필터)
        search = ctk.CTkFrame(self, fg_color="transparent")
        search.pack(fill="x", padx=12, pady=(0, 4))
        self._search_entry = ctk.CTkEntry(
            search, placeholder_text="🔍 포스트잇 내용 검색", height=30)
        self._search_entry.pack(side="left", fill="x", expand=True)
        self._search_entry.bind("<KeyRelease>", lambda e: self._load())
        ctk.CTkButton(search, text="초기화", width=60, height=30,
                      fg_color=("gray65", "gray35"),
                      command=self._clear_search).pack(side="left", padx=(6, 0))

        self._scroll = ctk.CTkScrollableFrame(self, fg_color="transparent")
        self._scroll.pack(fill="both", expand=True, padx=12, pady=4)

        ctk.CTkButton(self, text="닫기", width=80,
                      command=self.destroy).pack(anchor="e", padx=12, pady=8)

    def _clear_search(self):
        self._search_entry.delete(0, "end")
        self._load()

    def _load(self):
        for w in self._scroll.winfo_children():
            w.destroy()
        notes = self.db.get_all_sticky_notes()

        keyword = self._search_entry.get().strip().lower()
        if keyword:
            notes = [n for n in notes
                     if keyword in (n.get('content', '') or '').lower()]

        if not notes:
            msg = "검색 결과가 없습니다." if keyword else "포스트잇이 없습니다."
            ctk.CTkLabel(self._scroll, text=msg,
                         text_color="gray50").pack(pady=20)
            return
        for note in notes:
            self._add_row(note)

    def _add_row(self, note: dict):
        color = note.get('color', '#FFEB3B')
        content_preview = (note.get('content', '') or '(비어있음)')[:40]
        linked = note.get('linked_block_id')
        link_text = f"블록#{linked}" if linked else "독립"
        date_text = (note.get('created_at', '') or '')[:10]

        row = ctk.CTkFrame(self._scroll,
                           fg_color=("gray92", "gray20"),
                           corner_radius=8, border_width=2,
                           border_color=color)
        row.pack(fill="x", pady=3)

        # 색상 인디케이터
        ind = tk.Frame(row, bg=color, width=8)
        ind.pack(side="left", fill="y")

        info = ctk.CTkFrame(row, fg_color="transparent")
        info.pack(side="left", fill="x", expand=True, padx=8, pady=6)
        ctk.CTkLabel(info, text=content_preview, anchor="w",
                     font=ctk.CTkFont(size=12)).pack(anchor="w")
        ctk.CTkLabel(info, text=f"{link_text} | {date_text}",
                     text_color="gray50",
                     font=ctk.CTkFont(size=10)).pack(anchor="w")

        btn_f = ctk.CTkFrame(row, fg_color="transparent")
        btn_f.pack(side="right", padx=6, pady=4)
        ctk.CTkButton(btn_f, text="열기", width=55, height=26,
                      command=lambda n=note: self._open(n)).pack(side="left", padx=2)
        ctk.CTkButton(btn_f, text="삭제", width=55, height=26,
                      fg_color="#B71C1C",
                      command=lambda n=note: self._delete(n)).pack(side="left", padx=2)

    def _new_note(self):
        self.manager.create_note()
        self._load()

    def _open(self, note: dict):
        self.manager._open_note(note['id'], note)

    def _delete(self, note: dict):
        self.db.delete_sticky_note(note['id'])
        self._load()
