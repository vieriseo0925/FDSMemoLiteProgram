#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
FDS LITE 메모프로그램
자유메모 기반 경량 FDS 조사 메모 도구
"""

import sys
import os

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import customtkinter as ctk
from src.database import LiteDatabase
from src.gui.main_window import LiteMainWindow


def _apply_saved_theme(db: LiteDatabase):
    theme = db.get_setting('theme', 'System')
    ctk.set_appearance_mode(theme)


def main():
    # 테마 설정 (DB에서 불러오기)
    db = LiteDatabase()
    _apply_saved_theme(db)
    ctk.set_default_color_theme("blue")
    db.close()

    app = ctk.CTk()
    app.title("📝 FDS LITE 메모")
    app.geometry("1280x820")
    app.minsize(960, 640)

    # 아이콘 (있을 때만)
    icon_path = os.path.join(os.path.dirname(__file__), "icon.ico")
    if os.path.exists(icon_path):
        try:
            app.iconbitmap(icon_path)
        except Exception:
            pass

    window = LiteMainWindow(app)
    window.pack(fill="both", expand=True)

    # 종료 시 저장
    def on_close():
        try:
            window._save_memo()
        except Exception:
            pass
        app.destroy()

    app.protocol("WM_DELETE_WINDOW", on_close)
    app.mainloop()


if __name__ == "__main__":
    main()
