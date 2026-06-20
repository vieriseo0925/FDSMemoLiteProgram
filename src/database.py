# -*- coding: utf-8 -*-
"""FDS LITE 메모 - 데이터베이스 레이어"""

import sqlite3
import json
import os
from datetime import datetime
from typing import Optional


class LiteDatabase:
    def __init__(self, db_path: Optional[str] = None):
        if db_path is None:
            base = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
            db_path = os.path.join(base, 'data', 'lite_memo.db')
        os.makedirs(os.path.dirname(db_path), exist_ok=True)
        self.db_path = db_path
        self.conn = sqlite3.connect(db_path, check_same_thread=False)
        self.conn.row_factory = sqlite3.Row
        self._init_schema()

    def _init_schema(self):
        c = self.conn.cursor()
        c.executescript("""
            CREATE TABLE IF NOT EXISTS free_memo (
                id       INTEGER PRIMARY KEY CHECK (id = 1),
                content  TEXT DEFAULT '',
                updated  TEXT
            );
            INSERT OR IGNORE INTO free_memo (id, content, updated)
                VALUES (1, '', '');

            CREATE TABLE IF NOT EXISTS memo_blocks (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                title       TEXT    DEFAULT '',
                content     TEXT    DEFAULT '',
                po_account  TEXT    DEFAULT '',
                po_holder   TEXT    DEFAULT '',
                customer_no TEXT    DEFAULT '',
                cpty_account TEXT   DEFAULT '',
                cpty_name   TEXT    DEFAULT '',
                memo_date   TEXT    DEFAULT '',
                tags        TEXT    DEFAULT '[]',
                created_at  TEXT,
                updated_at  TEXT
            );

            CREATE TABLE IF NOT EXISTS memo_links (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                source_id  INTEGER NOT NULL,
                target_kw  TEXT    NOT NULL,
                target_id  INTEGER,
                created_at TEXT
            );

            CREATE TABLE IF NOT EXISTS sticky_notes (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                content         TEXT    DEFAULT '',
                color           TEXT    DEFAULT '#FFEB3B',
                pos_x           INTEGER DEFAULT 200,
                pos_y           INTEGER DEFAULT 200,
                width           INTEGER DEFAULT 220,
                height          INTEGER DEFAULT 160,
                is_pinned       INTEGER DEFAULT 0,
                linked_block_id INTEGER,
                created_at      TEXT,
                updated_at      TEXT
            );

            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT DEFAULT ''
            );

            CREATE INDEX IF NOT EXISTS idx_blocks_date  ON memo_blocks(memo_date);
            CREATE INDEX IF NOT EXISTS idx_blocks_po    ON memo_blocks(po_account);
            CREATE INDEX IF NOT EXISTS idx_blocks_cpty  ON memo_blocks(cpty_account);
            CREATE INDEX IF NOT EXISTS idx_links_source ON memo_links(source_id);
        """)
        self.conn.commit()

    # ──────────────────────────────────────
    # settings
    # ──────────────────────────────────────
    def get_setting(self, key: str, default: str = '') -> str:
        row = self.conn.execute(
            "SELECT value FROM settings WHERE key=?", (key,)
        ).fetchone()
        return row['value'] if row else default

    def set_setting(self, key: str, value: str):
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?,?) "
            "ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            (key, str(value))
        )
        self.conn.commit()

    # ──────────────────────────────────────
    # free_memo (단일 연속 문서)
    # ──────────────────────────────────────
    def load_free_memo(self) -> str:
        row = self.conn.execute("SELECT content FROM free_memo WHERE id=1").fetchone()
        return row['content'] if row else ''

    def save_free_memo(self, content: str):
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        self.conn.execute(
            "UPDATE free_memo SET content=?, updated=? WHERE id=1",
            (content, now)
        )
        self.conn.commit()

    # ──────────────────────────────────────
    # memo_blocks (케이스 인덱스 + 메타데이터)
    # ──────────────────────────────────────
    def upsert_block(self, data: dict) -> int:
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        tags_json = json.dumps(data.get('tags', []), ensure_ascii=False)
        if data.get('id'):
            self.conn.execute("""
                UPDATE memo_blocks SET title=?,content=?,po_account=?,po_holder=?,
                    customer_no=?,cpty_account=?,cpty_name=?,memo_date=?,
                    tags=?,updated_at=?
                WHERE id=?
            """, (
                data.get('title', ''), data.get('content', ''),
                data.get('po_account', ''), data.get('po_holder', ''),
                data.get('customer_no', ''), data.get('cpty_account', ''),
                data.get('cpty_name', ''), data.get('memo_date', ''),
                tags_json, now, data['id']
            ))
            self.conn.commit()
            return data['id']
        else:
            cur = self.conn.execute("""
                INSERT INTO memo_blocks
                    (title,content,po_account,po_holder,customer_no,
                     cpty_account,cpty_name,memo_date,tags,created_at,updated_at)
                VALUES (?,?,?,?,?,?,?,?,?,?,?)
            """, (
                data.get('title', ''), data.get('content', ''),
                data.get('po_account', ''), data.get('po_holder', ''),
                data.get('customer_no', ''), data.get('cpty_account', ''),
                data.get('cpty_name', ''), data.get('memo_date', ''),
                tags_json, now, now
            ))
            self.conn.commit()
            return cur.lastrowid

    def get_all_blocks(self) -> list[dict]:
        rows = self.conn.execute(
            "SELECT * FROM memo_blocks ORDER BY memo_date DESC, id DESC"
        ).fetchall()
        return [dict(r) for r in rows]

    def delete_block(self, block_id: int):
        self.conn.execute("DELETE FROM memo_blocks WHERE id=?", (block_id,))
        self.conn.execute("DELETE FROM memo_links WHERE source_id=? OR target_id=?",
                          (block_id, block_id))
        self.conn.commit()

    def clear_all_blocks(self):
        """전체 재인덱싱을 위해 모든 블록/링크 삭제"""
        self.conn.execute("DELETE FROM memo_blocks")
        self.conn.execute("DELETE FROM memo_links")
        self.conn.commit()

    def search_blocks(self, keyword: str = '', po_account: str = '',
                      customer_no: str = '', cpty_account: str = '',
                      cpty_name: str = '', memo_date: str = '') -> list[dict]:
        conditions = []
        params = []
        if keyword:
            conditions.append("(title LIKE ? OR content LIKE ?)")
            params += [f'%{keyword}%', f'%{keyword}%']
        if po_account:
            conditions.append("po_account LIKE ?")
            params.append(f'%{po_account}%')
        if customer_no:
            conditions.append("customer_no LIKE ?")
            params.append(f'%{customer_no}%')
        if cpty_account:
            conditions.append("cpty_account LIKE ?")
            params.append(f'%{cpty_account}%')
        if cpty_name:
            conditions.append("cpty_name LIKE ?")
            params.append(f'%{cpty_name}%')
        if memo_date:
            conditions.append("memo_date LIKE ?")
            params.append(f'%{memo_date}%')

        sql = "SELECT * FROM memo_blocks"
        if conditions:
            sql += " WHERE " + " AND ".join(conditions)
        sql += " ORDER BY memo_date DESC, id DESC"
        rows = self.conn.execute(sql, params).fetchall()
        return [dict(r) for r in rows]

    # ──────────────────────────────────────
    # memo_links (Obsidian 스타일)
    # ──────────────────────────────────────
    def save_links(self, source_id: int, keywords: list[str]):
        self.conn.execute(
            "DELETE FROM memo_links WHERE source_id=?", (source_id,)
        )
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        for kw in keywords:
            target = self.conn.execute(
                "SELECT id FROM memo_blocks WHERE title LIKE ? LIMIT 1",
                (f'%{kw}%',)
            ).fetchone()
            target_id = target['id'] if target else None
            self.conn.execute(
                "INSERT INTO memo_links (source_id,target_kw,target_id,created_at) "
                "VALUES (?,?,?,?)",
                (source_id, kw, target_id, now)
            )
        self.conn.commit()

    def get_links_for_block(self, block_id: int) -> list[dict]:
        rows = self.conn.execute(
            "SELECT * FROM memo_links WHERE source_id=?", (block_id,)
        ).fetchall()
        return [dict(r) for r in rows]

    def get_all_links(self) -> list[dict]:
        rows = self.conn.execute("SELECT * FROM memo_links").fetchall()
        return [dict(r) for r in rows]

    # ──────────────────────────────────────
    # sticky_notes
    # ──────────────────────────────────────
    def get_all_sticky_notes(self) -> list[dict]:
        rows = self.conn.execute(
            "SELECT * FROM sticky_notes ORDER BY created_at DESC"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_sticky_notes_for_block(self, block_id: int) -> list[dict]:
        rows = self.conn.execute(
            "SELECT * FROM sticky_notes WHERE linked_block_id=? ORDER BY created_at",
            (block_id,)
        ).fetchall()
        return [dict(r) for r in rows]

    def create_sticky_note(self, color: str = '#FFEB3B',
                           pos_x: int = 200, pos_y: int = 200,
                           linked_block_id: int = None) -> int:
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        cur = self.conn.execute(
            "INSERT INTO sticky_notes (content,color,pos_x,pos_y,linked_block_id,created_at,updated_at) "
            "VALUES ('',?,?,?,?,?,?)",
            (color, pos_x, pos_y, linked_block_id, now, now)
        )
        self.conn.commit()
        return cur.lastrowid

    def save_sticky_note(self, note_id: int, data: dict):
        now = datetime.now().strftime('%Y-%m-%d %H:%M:%S')
        self.conn.execute("""
            UPDATE sticky_notes SET content=?,color=?,pos_x=?,pos_y=?,
                width=?,height=?,is_pinned=?,linked_block_id=?,updated_at=?
            WHERE id=?
        """, (
            data.get('content', ''),
            data.get('color', '#FFEB3B'),
            data.get('pos_x', 200), data.get('pos_y', 200),
            data.get('width', 220), data.get('height', 160),
            int(data.get('is_pinned', 0)),
            data.get('linked_block_id'),
            now, note_id
        ))
        self.conn.commit()

    def delete_sticky_note(self, note_id: int):
        self.conn.execute("DELETE FROM sticky_notes WHERE id=?", (note_id,))
        self.conn.commit()

    def close(self):
        self.conn.close()
