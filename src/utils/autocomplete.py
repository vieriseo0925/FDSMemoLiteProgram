# -*- coding: utf-8 -*-
"""자동완성 데이터 및 텍스트 패턴 정의"""

import re
import platform

# 플랫폼별 기본 폰트
DEFAULT_FONT = "AppleGothic" if platform.system() == "Darwin" else "맑은 고딕"

# ──────────────────────────────────────────────
# 금융기관 약어 사전
# ──────────────────────────────────────────────
BANK_ABBR: dict[str, str] = {
    # 시중은행
    '국민': '국민은행', 'KB': '국민은행', 'kb': '국민은행',
    '신한': '신한은행',
    '농협': '농협은행', 'NH': '농협은행', 'nh': '농협은행',
    '기업': '기업은행', 'IBK': '기업은행', 'ibk': '기업은행',
    '우리': '우리은행',
    '하나': '하나은행',
    '씨티': '한국씨티은행',
    '산업': '산업은행', 'KDB': '산업은행', 'kdb': '산업은행',
    'SC': 'SC제일은행', 'sc': 'SC제일은행',
    # 지방은행
    '경남': '경남은행', '광주': '광주은행', '대구': '대구은행',
    '부산': '부산은행', '전북': '전북은행', '제주': '제주은행',
    # 인터넷은행
    '카카오': '카카오뱅크', '카뱅': '카카오뱅크',
    '케이': '케이뱅크', 'K뱅크': '케이뱅크',
    '토스': '토스뱅크',
    # 특수
    '수협': '수협은행', '새마을': '새마을금고',
    '산림': '산림조합', '저축': '저축은행', '신협': '신협',
    '우체국': '우체국', '우정': '우체국',
    # 단축
    '카': '카카오뱅크', '케': '케이뱅크', '토': '토스뱅크',
}

# ──────────────────────────────────────────────
# 업무 용어 약어 사전
# ──────────────────────────────────────────────
PHRASE_ABBR: dict[str, str] = {
    '기거': '기거래 없음',
    '피해신': '피해신고 접수',
    '피신': '피해신고 접수',
    '사신': '사기계좌 신고',
    '보피': '보이스피싱 피해',
    '전금': '전기통신금융사기',
    '정처': '정상처리 부탁드립니다',
    '임시': '임시조치(입금/지급 정지)',
    '세탁의': '세탁계좌 의심',
    '대포의': '대포통장 의심',
    '조사중': '조사중',
    '확인중': '확인중',
    '조완': '조사완료',
    '이첩': '타기관 이첩',
}

ALL_ABBR: dict[str, str] = {**BANK_ABBR, **PHRASE_ABBR}

# ──────────────────────────────────────────────
# 키워드 자동 서식 규칙
# (pattern, tag_name)  — tag_name은 에디터에서 정의
# ──────────────────────────────────────────────
FORMAT_RULES: list[tuple] = [
    (re.compile(r'사기피해'),     'kw_red'),       # 빨간 볼드
    (re.compile(r'피해사기'),     'kw_red'),
    (re.compile(r'사기의심'),     'kw_orange'),    # 주황 볼드
    (re.compile(r'의심사기'),     'kw_orange'),
    (re.compile(r'피해확인'),     'kw_amber'),     # 노란 볼드
    (re.compile(r'확인피해'),     'kw_amber'),
    (re.compile(r'피해의심'),     'kw_sky'),       # 하늘 볼드
    (re.compile(r'보이스피싱'),   'kw_red'),
    (re.compile(r'전화금융사기'), 'kw_red'),
    (re.compile(r'대포통장'),     'kw_orange'),
    (re.compile(r'세탁계좌'),     'kw_orange'),
    (re.compile(r'기거래\s*없음'), 'kw_blue'),     # 파란 볼드
    (re.compile(r'정상처리'),     'kw_green'),     # 초록 볼드
]

# ──────────────────────────────────────────────
# 계좌번호 패턴
# ──────────────────────────────────────────────
# 우체국 구계좌: 6-2-6
PO_ACCT_OLD = re.compile(r'\b(\d{6})-(\d{2})-(\d{6})\b')
# 우체국 신계좌: 3-2-7
PO_ACCT_NEW = re.compile(r'\b(\d{3})-(\d{2})-(\d{7})\b')
# 일반 계좌번호 (10~16자리 숫자 연속)
GENERAL_ACCT = re.compile(r'\b(\d{10,16})\b')


def get_bank_suggestions(word: str) -> list[tuple[str, str]]:
    """입력 단어로 시작하는 은행 약어 후보 반환"""
    word_lower = word.lower()
    results = []
    seen = set()
    for abbr, full in BANK_ABBR.items():
        if abbr.lower().startswith(word_lower) and abbr != word:
            if full not in seen:
                results.append((abbr, full))
                seen.add(full)
    return results[:8]


def get_all_suggestions(word: str) -> list[tuple[str, str]]:
    """입력 단어로 시작하는 모든 약어 후보 반환"""
    word_lower = word.lower()
    results = []
    seen = set()
    for abbr, full in ALL_ABBR.items():
        if abbr.lower().startswith(word_lower) and abbr.lower() != word_lower:
            if full not in seen:
                results.append((abbr, full))
                seen.add(full)
    return results[:8]


def korean_amount(num: int) -> str:
    """정수를 한국식 화폐 단위(조/억/만)로 표기. 예: 150000000 → '1억 5,000만'"""
    if num <= 0:
        return f"{num:,}"
    parts = []
    rest = num
    for value, name in ((10**12, '조'), (10**8, '억'), (10**4, '만')):
        q = rest // value
        if q:
            parts.append(f"{q:,}{name}")
            rest %= value
    if rest:
        parts.append(f"{rest:,}")
    return " ".join(parts)


def format_amount(text: str) -> str | None:
    """숫자 텍스트를 콤마 포함 금액 형식으로 변환. 변환 불가면 None.

    '원'이 붙으면 대한민국 화폐로 인식해 콤마 + 한국식 단위를 함께 표기.
    예: '1000000원' → '1,000,000원 (100만원)'
    """
    cleaned = text.replace(',', '').replace('원', '').strip()
    if not cleaned.isdigit():
        return None
    num = int(cleaned)
    has_won = text.strip().endswith('원')
    if len(cleaned) < 4:
        return None
    # '원'이 없으면 금액으로 처리하지 않음 (계좌번호 오인식 방지)
    if not has_won:
        return None
    # 원 단위: 만 단위 이상이면 한국식 표기를 괄호로 덧붙임
    if num >= 10000:
        kor = korean_amount(num)
        if kor and kor != f"{num:,}":
            return f"{num:,}원 ({kor}원)"
    return f"{num:,}원"


# ──────────────────────────────────────────────
# 은행별 계좌번호 자릿수/하이픈 패턴
# (금융결제원·은행 공시 자료 기반, 일부 인터넷은행은 통용 형식)
# 같은 은행이라도 신/구 체계가 병행되어 여러 패턴을 허용
# ──────────────────────────────────────────────
BANK_ACCT_PATTERNS: dict[str, list[tuple]] = {
    '국민은행':     [(6, 2, 6)],                 # 14
    '신한은행':     [(3, 3, 6), (3, 2, 6)],      # 12(신) / 11(구)
    '우리은행':     [(4, 3, 6)],                 # 13
    '하나은행':     [(3, 6, 5)],                 # 14
    '농협은행':     [(3, 4, 4, 2), (6, 2, 6)],   # 13 / 구 14
    '기업은행':     [(3, 6, 2, 3)],              # 14
    'SC제일은행':   [(3, 2, 6)],                 # 11
    '한국씨티은행': [(3, 6, 3)],                 # 12
    '산업은행':     [(3, 6, 3)],                 # 12 (추정)
    '부산은행':     [(3, 4, 4, 2)],              # 13
    '경남은행':     [(3, 4, 4, 2)],              # 13 (추정)
    '대구은행':     [(3, 2, 6, 1), (3, 2, 6)],   # 12 / 11
    '카카오뱅크':   [(4, 2, 7)],                 # 13 (3333-xx-xxxxxxx)
    '케이뱅크':     [(3, 3, 6)],                 # 12 (통용)
    '토스뱅크':     [(4, 4, 4)],                 # 12 (통용)
    '우체국':       [(6, 2, 6), (3, 2, 7)],      # 14(구) / 12(우편대체·지로)
}


def resolve_bank(word: str) -> str | None:
    """단어(약어 또는 정식명)를 BANK_ACCT_PATTERNS의 정규 은행명으로 해석"""
    if word in BANK_ACCT_PATTERNS:
        return word
    full = BANK_ABBR.get(word)
    if full and full in BANK_ACCT_PATTERNS:
        return full
    return None


def format_bank_account(bank_word: str, digits: str) -> str | None:
    """은행명 + 숫자열을 해당 은행 패턴의 하이픈 형식으로 변환. 매칭 없으면 None.

    예: format_bank_account('신한', '110123456789') → '110-123-456789'
    """
    canon = resolve_bank(bank_word)
    if not canon:
        return None
    digits = digits.replace('-', '')
    if not digits.isdigit():
        return None
    for groups in BANK_ACCT_PATTERNS[canon]:
        if sum(groups) == len(digits):
            parts = []
            i = 0
            for g in groups:
                parts.append(digits[i:i + g])
                i += g
            return '-'.join(parts)
    return None


# 하이픈 포함 계좌번호 후보 (그룹 2~4개) — 길이 필터로 날짜 등 오검출 방지
HYPHEN_ACCT = re.compile(r'\b\d{2,6}(?:-\d{1,7}){1,3}\b')


def detect_accounts(text: str) -> list[tuple[int, int]]:
    """우체국 + 하이픈 형식 계좌번호의 (start, end) 위치 목록 (총 10~14자리)"""
    spans = []
    seen = set()
    for m in HYPHEN_ACCT.finditer(text):
        digits = m.group(0).replace('-', '')
        if 10 <= len(digits) <= 14:
            span = (m.start(), m.end())
            spans.append(span)
            seen.add(span)
    return spans


def detect_po_account(text: str) -> list[dict]:
    """텍스트에서 우체국 계좌번호 패턴 검출"""
    accounts = []
    for m in PO_ACCT_OLD.finditer(text):
        accounts.append({
            'raw': m.group(0),
            'type': '구계좌',
            'normalized': m.group(0).replace('-', ''),
            'start': m.start(),
            'end': m.end(),
        })
    for m in PO_ACCT_NEW.finditer(text):
        accounts.append({
            'raw': m.group(0),
            'type': '신계좌',
            'normalized': m.group(0).replace('-', ''),
            'start': m.start(),
            'end': m.end(),
        })
    return accounts
