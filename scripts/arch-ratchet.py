#!/usr/bin/env python3
"""Build-free structural, inline-test, #[path], and registration-tax ratchets.

Checks against baselines in architecture/:
  1. architecture/inline-tests.baseline: per-file inline #[cfg(test)] line count in production .rs files
     (only falls; unlisted files cap at 50 lines, and any newly added inline test body over 50 lines fails).
  2. architecture/path-attr.baseline: #[path = "..."] in production src/ is allowed only on #[cfg(test)]
     modules pointing to a sibling `*_tests.rs` or `tests/fixtures/`; existing baselined uses may only shrink.
  3. architecture/metrics.baseline: structural metrics R2, R3, R4, R5, R7, R8, R11 (all only fall).
  4. R1 registration tax (report-only warning): warns if a PR adds a Request:: variant named in >3
     hand-written non-test files.

Usage:
  python3 -B scripts/arch-ratchet.py --self-test
  python3 -B scripts/arch-ratchet.py --dump-all [ROOT]
  python3 -B scripts/arch-ratchet.py [--check] [--base-dir DIR] [--base-ref REF] [ROOT]
"""
import argparse
import importlib.util
import re
import subprocess
import sys
import tempfile
from pathlib import Path

INLINE_LIMIT = 50
R1_FILE_LIMIT = 3

RAW_STR = re.compile(r'[bc]?r(#*)"')
CHAR_LIT = re.compile(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'")
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
PATH_ATTR = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')
WEB_OP = re.compile(r"""\bop\s*:\s*['"][^'"]+['"]""")
TAURI_JSON_OP = re.compile(r'json!\s*\(\s*\{\s*"op"')
INCLUDE_STR_RS = re.compile(r'include_str!\s*\([^)]*\.rs["\']')
REQUEST_REF = re.compile(r"\bRequest::")
MUTEX_SESSIONS = re.compile(r"Mutex\s*<\s*(?:\w+::)*Sessions\s*>")
IMPL_SESSIONS = re.compile(r"\bimpl\s+Sessions\s*\{")
SESSIONS_TESTS_REF = re.compile(r"\bsessions::tests(?:::|_)")
TOP_FN = re.compile(r"^(?:pub(?:\s*\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_]\w*)", re.M)
VIS_FN = re.compile(r"\bpub(?:\s*\([^)]*\))?\s+(?:async\s+)?(?:unsafe\s+)?fn\s+[A-Za-z_]\w*")
REQUEST_ENUM_HEADER = re.compile(r"\bpub(?:\s*\([^)]*\))?\s+enum\s+Request\b")
ENUM_VARIANT = re.compile(r"^(?:r#)?([A-Za-z_][A-Za-z0-9_]*)\b")

# Fallback source/not-source patterns identical to scripts/measure/scorecard.py when scorecard is absent (e.g. self-test)
DEFAULT_SOURCE = re.compile(r"\.(rs|ts|tsx|css|py|sh)$")
DEFAULT_NOT_SOURCE = re.compile(r"(^|/)(tests?|fixtures)/|_tests?\.rs$|/tests\.rs$|\.spec\.ts$|\.test\.m?[jt]sx?$|(^|/)i18n/areas/")


def load_source_filters(script_dir: Path):
    card_path = script_dir / "measure/scorecard.py"
    if card_path.is_file():
        spec = importlib.util.spec_from_file_location("arch_scorecard", card_path)
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.SOURCE, mod.NOT_SOURCE
    return DEFAULT_SOURCE, DEFAULT_NOT_SOURCE


def blank_non_code(src: str) -> str:
    """Replace Rust comments, strings, and char literals with spaces while preserving newlines."""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c in "bcr" and (m := RAW_STR.match(src, i)) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            close = '"' + m.group(1)
            j = src.find(close, m.end())
            j = n if j < 0 else j + len(close)
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c == '"' or (c in "bc" and src.startswith(c + '"', i) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))):
            j = i + (2 if c in "bc" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(n, j + 1)
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c == "'" and (m := CHAR_LIT.match(src, i)):
            out.append(" " * (m.end() - i))
            i = m.end()
        else:
            out.append(c)
            i += 1
    return "".join(out)


def blank_comments_only(src: str) -> str:
    """Replace Rust comments with spaces while keeping string literals intact (for #[path] and include_str!)."""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth += 1
                    j += 2
                elif src.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c in "bcr" and (m := RAW_STR.match(src, i)) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            close = '"' + m.group(1)
            j = src.find(close, m.end())
            j = n if j < 0 else j + len(close)
            out.append(src[i:j])
            i = j
        elif c == '"' or (c in "bc" and src.startswith(c + '"', i) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))):
            j = i + (2 if c in "bc" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j = min(n, j + 1)
            out.append(src[i:j])
            i = j
        else:
            out.append(c)
            i += 1
    return "".join(out)


def find_close_brace(clean: str, open_idx: int) -> int:
    depth = 0
    for q in range(open_idx, len(clean)):
        ch = clean[q]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return q
    return len(clean) - 1


def cfg_test_spans(clean: str) -> list[tuple[int, int, bool]]:
    """Return non-overlapping (start, end, is_block) spans of #[cfg(test)] items."""
    spans: list[tuple[int, int, bool]] = []
    n = len(clean)
    for m in CFG_TEST.finditer(clean):
        idx = m.start()
        if any(a <= idx <= b for a, b, _ in spans):
            continue
        q = m.end()
        while q < n:
            while q < n and clean[q].isspace():
                q += 1
            if clean.startswith("#[", q):
                d = 0
                while q < n:
                    if clean[q] == "[":
                        d += 1
                    elif clean[q] == "]":
                        d -= 1
                        if d == 0:
                            q += 1
                            break
                    q += 1
                continue
            break
        nest = 0
        while q < n and (nest or clean[q] not in "{;,}"):
            if clean[q:q + 2] == "->":
                q += 2
                continue
            ch = clean[q]
            if ch in "([":
                nest += 1
            elif ch == "<" and q > 0 and (clean[q - 1].isalnum() or clean[q - 1] in "_:"):
                nest += 1
            elif ch in ")]>":
                nest = max(0, nest - 1)
            q += 1
        if q < n:
            is_block = clean[q] == "{"
            if is_block:
                end = find_close_brace(clean, q)
            elif clean[q] == "}":
                end = q - 1
            else:
                end = q
            spans.append((idx, end, is_block))
    return spans


def strip_cfg_test(src: str) -> str:
    clean = blank_non_code(src)
    spans = cfg_test_spans(clean)
    if not spans:
        return clean
    out = list(clean)
    for a, b, _ in spans:
        for k in range(a, b + 1):
            if out[k] != "\n":
                out[k] = " "
    return "".join(out)


def list_rs_files(root: Path) -> list[str]:
    ls = subprocess.run(["git", "-C", str(root), "ls-files", "*.rs"], capture_output=True, text=True)
    if ls.returncode == 0 and ls.stdout.strip():
        return sorted(p for p in ls.stdout.splitlines() if (root / p).is_file())
    return sorted(
        str(p.relative_to(root))
        for p in root.rglob("*.rs")
        if "target" not in p.parts and ".git" not in p.parts and p.is_file()
    )


def inline_test_blocks_in_text(raw: str) -> list[int]:
    """Return line counts of each inline #[cfg(test)] { ... } block in a Rust file."""
    clean = blank_non_code(raw)
    lines = clean.split("\n")
    starts: list[int] = []
    pos = 0
    for l in lines:
        starts.append(pos)
        pos += len(l) + 1

    def line_of(p: int) -> int:
        lo, hi = 0, len(starts) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if starts[mid] <= p:
                lo = mid
            else:
                hi = mid - 1
        return lo

    return [line_of(b) - line_of(a) + 1 for a, b, is_block in cfg_test_spans(clean) if is_block]


def scan_inline_tests(root: Path, source_re, not_source_re) -> dict[str, list[int]]:
    """Return {rel_path: [block_lines, ...]} for production .rs files that have inline #[cfg(test)] blocks."""
    out: dict[str, list[int]] = {}
    for rel in list_rs_files(root):
        if not source_re.search(rel) or not_source_re.search(rel):
            continue
        blocks = inline_test_blocks_in_text((root / rel).read_text(encoding="utf-8", errors="replace"))
        if blocks:
            out[rel] = blocks
    return out


def is_allowed_test_path_target(target: str) -> bool:
    """Allowed test #[path] target: sibling `*_tests.rs` or a path into `tests/fixtures/`."""
    if "/" not in target and target.endswith("_tests.rs"):
        return True
    if "tests/fixtures/" in target or target.startswith("fixtures/"):
        return True
    return False


def scan_path_attrs(root: Path) -> set[tuple[str, str, str]]:
    """Return set of (kind, rel_path, target) for every non-allowed #[path = "..."] under crates/*/src and app/src-tauri/src."""
    disallowed: set[tuple[str, str, str]] = set()
    for rel in list_rs_files(root):
        if not (re.match(r"^(crates/[^/]+/src|app/src-tauri/src)/", rel)):
            continue
        raw = (root / rel).read_text(encoding="utf-8", errors="replace")
        nocomments = blank_comments_only(raw)
        lines = nocomments.splitlines()
        name = Path(rel).name
        file_is_test = name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_") or "/tests/" in rel
        for idx, line in enumerate(lines):
            for m in PATH_ATTR.finditer(line):
                target = m.group(1)
                # Check adjacent attributes (up to 3 lines before / 2 lines after, stopping at blank or `;`/`{`)
                ctx_lines = [line]
                for k in range(idx - 1, max(-1, idx - 4), -1):
                    s = lines[k].strip()
                    if not s or s.endswith((";", "{", "}")):
                        break
                    ctx_lines.append(s)
                for k in range(idx + 1, min(len(lines), idx + 3)):
                    s = lines[k].strip()
                    if not s:
                        break
                    ctx_lines.append(s)
                    if s.endswith((";", "{")):
                        break
                has_cfg_test = any(CFG_TEST.search(c) for c in ctx_lines)
                is_test = has_cfg_test or file_is_test
                if is_test and is_allowed_test_path_target(target):
                    continue
                kind = "test" if is_test else "prod"
                disallowed.add((kind, rel, target))
    return disallowed


def scan_metrics(root: Path) -> dict[str, int]:
    """Measure structural metrics R2, R3, R4, R5, R7, R8, R11 on root."""
    core_src = root / "crates/nunchiro-core/src"
    all_rs = list_rs_files(root)

    # R2: variants in top-level `pub(...) enum Request` across crates/nunchiro-core/src
    r2_legacy = len(scan_request_variants(root, all_rs))

    # R3: Request:: in production code of server.rs, server/, http/, sessions.rs
    r3 = 0
    for rel in all_rs:
        if rel in ("crates/nunchiro-core/src/server.rs", "crates/nunchiro-core/src/sessions.rs") or rel.startswith(
            ("crates/nunchiro-core/src/server/", "crates/nunchiro-core/src/http/")
        ):
            name = Path(rel).name
            if name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_") or "/tests/" in rel:
                continue
            prod = strip_cfg_test((root / rel).read_text(encoding="utf-8", errors="replace"))
            r3 += len(REQUEST_REF.findall(prod))

    # R4: Mutex<Sessions> in production code across crates/nunchiro-core/src/
    r4 = 0
    for rel in all_rs:
        if not rel.startswith("crates/nunchiro-core/src/"):
            continue
        name = Path(rel).name
        if name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_") or "/tests/" in rel:
            continue
        prod = strip_cfg_test((root / rel).read_text(encoding="utf-8", errors="replace"))
        r4 += len(MUTEX_SESSIONS.findall(prod))

    # R5: op: '...' in web/src (non-test, non-*.gen.ts) and json!({"op" in app/src-tauri/src
    r5_web = 0
    web_src = root / "web/src"
    if web_src.is_dir():
        for p in sorted(web_src.rglob("*")):
            if not p.is_file() or p.suffix not in (".ts", ".tsx", ".js", ".jsx"):
                continue
            if p.name.endswith((".gen.ts", ".spec.ts", ".test.ts", ".test.tsx")):
                continue
            r5_web += len(WEB_OP.findall(p.read_text(encoding="utf-8", errors="replace")))
    r5_tauri = 0
    for rel in all_rs:
        if not rel.startswith("app/src-tauri/src/"):
            continue
        name = Path(rel).name
        if name == "tests.rs" or name.endswith("_tests.rs"):
            continue
        txt = blank_comments_only((root / rel).read_text(encoding="utf-8", errors="replace"))
        # strip #[cfg(test)] block text for production count
        clean = blank_non_code((root / rel).read_text(encoding="utf-8", errors="replace"))
        spans = cfg_test_spans(clean)
        if spans:
            chars = list(txt)
            for a, b, _ in spans:
                for k in range(a, min(b + 1, len(chars))):
                    if chars[k] != "\n":
                        chars[k] = " "
            txt = "".join(chars)
        r5_tauri += len(TAURI_JSON_OP.findall(txt))

    # R7: include_str! of .rs files across crates/ and app/src-tauri/ (tests included)
    r7 = 0
    for rel in all_rs:
        if not rel.startswith(("crates/", "app/src-tauri/")):
            continue
        txt = blank_comments_only((root / rel).read_text(encoding="utf-8", errors="replace"))
        r7 += len(INCLUDE_STR_RS.findall(txt))

    # R8: Sessions struct fields, visible methods, and production files with impl Sessions
    r8_fields = 0
    sessions_rs = core_src / "sessions.rs"
    if sessions_rs.is_file():
        prod_s = strip_cfg_test(sessions_rs.read_text(encoding="utf-8", errors="replace"))
        m = re.search(r"\bstruct\s+Sessions\s*\{", prod_s)
        if m:
            body = prod_s[m.end():find_close_brace(prod_s, m.end() - 1)]
            # Count top-level field declarations (lines containing `:` outside attributes)
            r8_fields = sum(
                1 for line in body.splitlines()
                if line.strip() and not line.strip().startswith("#[") and ":" in line
            )
    r8_vis_methods = 0
    r8_impl_files = 0
    for rel in all_rs:
        if not rel.startswith("crates/nunchiro-core/src/"):
            continue
        name = Path(rel).name
        if name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_") or "/tests/" in rel:
            continue
        prod = strip_cfg_test((root / rel).read_text(encoding="utf-8", errors="replace"))
        matches = list(IMPL_SESSIONS.finditer(prod))
        if not matches:
            continue
        r8_impl_files += 1
        for m in matches:
            brace = m.end() - 1
            body = prod[brace + 1:find_close_brace(prod, brace)]
            depth = 0
            for line in body.splitlines():
                if depth == 0 and VIS_FN.search(line):
                    r8_vis_methods += 1
                depth += line.count("{") - line.count("}")

    # R11: imports/references of sessions::tests outside sessions + helper/fn counts in sessions/tests.rs
    r11_mods: set[str] = set()
    r11_files = 0
    for rel in all_rs:
        if not rel.startswith("crates/nunchiro-core/src/"):
            continue
        if rel == "crates/nunchiro-core/src/sessions.rs" or rel.startswith("crates/nunchiro-core/src/sessions/"):
            continue
        clean = blank_non_code((root / rel).read_text(encoding="utf-8", errors="replace"))
        if SESSIONS_TESTS_REF.search(clean):
            r11_files += 1
            sub = rel.removeprefix("crates/nunchiro-core/src/")
            top = sub.split("/", 1)[0].removesuffix(".rs")
            r11_mods.add(top)

    r11_fns = 0
    r11_helpers = 0
    st_path = core_src / "sessions/tests.rs"
    if st_path.is_file():
        st_lines = st_path.read_text(encoding="utf-8", errors="replace").splitlines()
        for i, line in enumerate(st_lines):
            if TOP_FN.match(line):
                r11_fns += 1
                # Check contiguous attribute block directly above for #[test]
                j = i - 1
                is_test = False
                while j >= 0:
                    s = st_lines[j].strip()
                    if not s or s.startswith("//"):
                        break
                    if "#[test]" in s:
                        is_test = True
                    if not s.startswith("#["):
                        break
                    j -= 1
                if not is_test:
                    r11_helpers += 1

    return {
        "r11_sessions_tests_external_files": r11_files,
        "r11_sessions_tests_external_modules": len(r11_mods),
        "r11_sessions_tests_fns": r11_fns,
        "r11_sessions_tests_helpers": r11_helpers,
        "r2_legacy_request_variants": r2_legacy,
        "r3_transport_request_refs": r3,
        "r4_mutex_sessions_refs": r4,
        "r5_tauri_json_op": r5_tauri,
        "r5_web_op_literals": r5_web,
        "r7_include_str_rs": r7,
        "r8_sessions_fields": r8_fields,
        "r8_sessions_impl_files": r8_impl_files,
        "r8_sessions_visible_methods": r8_vis_methods,
    }


def strip_leading_attrs(text: str) -> str:
    """Strip leading balanced `#[...]` attribute trees by bracket depth."""
    i, n = 0, len(text)
    while True:
        while i < n and text[i].isspace():
            i += 1
        if i < n and text[i] == "#":
            j = i + 1
            while j < n and text[j].isspace():
                j += 1
            if j < n and text[j] == "[":
                depth = 0
                while j < n:
                    if text[j] == "[":
                        depth += 1
                    elif text[j] == "]":
                        depth -= 1
                        if depth == 0:
                            j += 1
                            break
                    j += 1
                if depth != 0:
                    raise ValueError(f"unclosed attribute in Request enum: {text[i:i + 40]!r}")
                i = j
                continue
        break
    return text[i:].strip()


def extract_request_variants(src: str) -> set[str]:
    """Extract variant names from top-level (brace depth 0) `pub(...) enum Request` in Rust source.

    Fails closed (raises ValueError) if a top-level `enum Request` has 0 parsed variants or any
    non-empty comma-delimited entry fails to resolve to a unique variant identifier.
    """
    prod = strip_cfg_test(src)
    n = len(prod)
    variants: set[str] = set()
    for m in REQUEST_ENUM_HEADER.finditer(prod):
        # Require top-level (brace depth 0) to ignore nested `mod dummy { pub enum Request { ... } }`.
        prefix = prod[:m.start()]
        if prefix.count("{") - prefix.count("}") != 0:
            continue
        q = m.end()
        while q < n and prod[q].isspace():
            q += 1
        # Optional generics `<...>`
        if q < n and prod[q] == "<":
            angle = 0
            while q < n:
                if prod[q:q + 2] == "->":
                    q += 2
                    continue
                if prod[q] == "<":
                    angle += 1
                elif prod[q] == ">":
                    angle -= 1
                    if angle == 0:
                        q += 1
                        break
                q += 1
            if angle != 0:
                raise ValueError("unclosed generic parameter list on `enum Request`")
            while q < n and prod[q].isspace():
                q += 1
        # Optional `where ...` clause before `{`
        if prod[q:].startswith("where") and (q + 5 == n or not (prod[q + 5].isalnum() or prod[q + 5] == "_")):
            nest = 0
            while q < n and (nest or prod[q] not in "{;"):
                if prod[q:q + 2] == "->":
                    q += 2
                    continue
                ch = prod[q]
                if ch in "([<":
                    nest += 1
                elif ch in ")]>":
                    nest = max(0, nest - 1)
                q += 1
        if q >= n or prod[q] != "{":
            if q < n and prod[q] == ";":
                continue
            raise ValueError(f"expected `{{` opening `enum Request` body near: {prod[m.start():m.start() + 40]!r}")
        close = find_close_brace(prod, q)
        if close <= q or prod[close] != "}":
            raise ValueError("unclosed `enum Request` body")
        body = prod[q + 1:close]

        # Split body into top-level comma-separated items (ignoring nested `{...}`, `(...)`, `[...]`)
        items: list[str] = []
        buf: list[str] = []
        depth = 0
        for ch in body:
            if ch in "{([":
                depth += 1
                buf.append(ch)
            elif ch in "})]":
                depth = max(0, depth - 1)
                buf.append(ch)
            elif ch == "," and depth == 0:
                items.append("".join(buf))
                buf = []
            else:
                buf.append(ch)
        if buf:
            items.append("".join(buf))

        enum_variants: set[str] = set()
        for item in items:
            if not item.strip():
                continue
            s = strip_leading_attrs(item)
            if not s:
                raise ValueError(f"Request variant entry has attributes but no identifier: {item!r}")
            vm = ENUM_VARIANT.match(s)
            if not vm:
                raise ValueError(f"unparseable Request variant entry: {s!r}")
            ident = vm.group(1)
            rest = s[vm.end():].lstrip()
            if rest and rest[0] not in "{(=":
                raise ValueError(f"unexpected tokens after Request variant `{ident}`: {rest!r}")
            if ident in enum_variants:
                raise ValueError(f"duplicate Request variant identifier `{ident}`")
            enum_variants.add(ident)
        if not enum_variants:
            raise ValueError("found top-level `enum Request` with 0 parsed variants")
        dup = variants & enum_variants
        if dup:
            raise ValueError(f"duplicate top-level Request variants: {sorted(dup)}")
        variants |= enum_variants
    return variants


def scan_request_variants(root: Path, all_rs: list[str] | None = None) -> set[str]:
    """Scan all production .rs files in crates/nunchiro-core/src for top-level `enum Request` variants."""
    files = all_rs if all_rs is not None else list_rs_files(root)
    variants: set[str] = set()
    for rel in files:
        if not rel.startswith("crates/nunchiro-core/src/"):
            continue
        name = Path(rel).name
        if name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_") or "/tests/" in rel:
            continue
        found = extract_request_variants((root / rel).read_text(encoding="utf-8", errors="replace"))
        dup = variants & found
        if dup:
            raise ValueError(f"duplicate top-level Request variants across files: {sorted(dup)}")
        variants |= found
    return variants


def r1_warnings(root: Path, base_api_text: str | None, source_re, not_source_re) -> list[str]:
    """R1 report-only check: warn if a new Request:: variant is named in >3 hand-written non-test files."""
    if base_api_text is None:
        return []
    head_api = root / "crates/nunchiro-core/src/api.rs"
    if not head_api.is_file():
        return []
    new_variants = sorted(extract_request_variants(head_api.read_text(encoding="utf-8", errors="replace")) - extract_request_variants(base_api_text))
    if not new_variants:
        return []
    non_test_files = [
        rel for rel in list_rs_files(root)
        if source_re.search(rel) and not not_source_re.search(rel) and not rel.endswith(".gen.rs")
    ]
    warns: list[str] = []
    for var in new_variants:
        pat = re.compile(rf"\bRequest::{re.escape(var)}\b")
        hit_files = []
        for rel in non_test_files:
            prod = strip_cfg_test((root / rel).read_text(encoding="utf-8", errors="replace"))
            if pat.search(prod):
                hit_files.append(rel)
        if len(hit_files) > R1_FILE_LIMIT:
            warns.append(
                f"R1 registration tax (report-only): new `Request::{var}` is named in {len(hit_files)} "
                f"hand-written non-test files (target <= {R1_FILE_LIMIT}): {', '.join(hit_files[:6])}"
            )
    return warns


def parse_kv_int(text: str) -> dict[str, int]:
    out: dict[str, int] = {}
    for raw in text.splitlines():
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        a, b = s.split(None, 1)
        out[a] = int(b)
    return out


def parse_count_path(text: str) -> dict[str, int]:
    out: dict[str, int] = {}
    for raw in text.splitlines():
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        n, p = s.split(None, 1)
        out[p.strip()] = int(n)
    return out


def parse_path_attr_baseline(text: str) -> set[tuple[str, str, str]]:
    out: set[tuple[str, str, str]] = set()
    for raw in text.splitlines():
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        kind, path, target = s.split(None, 2)
        out.add((kind, path, target))
    return out


def format_inline_baseline(inline_blocks: dict[str, list[int]]) -> str:
    lines = [
        "# Inline #[cfg(test)] line counts in production .rs files exceeding the 50-line cap.",
        "# Format: `<lines> <path>` sorted by path. Listed files may only shrink; unlisted files cap at 50 lines.",
    ]
    for path in sorted(inline_blocks):
        total = sum(inline_blocks[path])
        if total > INLINE_LIMIT:
            lines.append(f"{total} {path}")
    return "\n".join(lines) + "\n"


def format_path_attr_baseline(entries: set[tuple[str, str, str]]) -> str:
    lines = [
        "# Non-allowed #[path = \"...\"] attributes under crates/*/src and app/src-tauri/src.",
        "# Allowed without listing: #[cfg(test)] pointing to sibling `*_tests.rs` or `tests/fixtures/`.",
        "# Format: `<kind> <path> <target>` sorted. Entries may only be removed.",
    ]
    for kind, path, target in sorted(entries):
        lines.append(f"{kind} {path} {target}")
    return "\n".join(lines) + "\n"


def format_metrics_baseline(metrics: dict[str, int]) -> str:
    lines = [
        "# Structural architecture metrics (R2, R3, R4, R5, R7, R8, R11). Numbers may only fall.",
    ]
    for k in sorted(metrics):
        lines.append(f"{k} {metrics[k]}")
    return "\n".join(lines) + "\n"


def evaluate_all(
    head_inline: dict[str, list[int]],
    base_inline: dict[str, list[int]] | None,
    base_inline_listed: dict[str, int],
    head_inline_listed: dict[str, int] | None,
    head_paths: set[tuple[str, str, str]],
    base_paths: set[tuple[str, str, str]] | None,
    base_path_listed: set[tuple[str, str, str]],
    head_path_listed: set[tuple[str, str, str]] | None,
    head_metrics: dict[str, int],
    base_metrics: dict[str, int] | None,
    base_metrics_listed: dict[str, int],
    head_metrics_listed: dict[str, int] | None,
) -> list[str]:
    bad: list[str] = []

    # 1. Inline tests
    base_inline_totals = {p: sum(b) for p, b in (base_inline or {}).items()}
    for p, blocks in sorted(head_inline.items()):
        total = sum(blocks)
        if p in base_inline_listed:
            cap = max(base_inline_listed[p], base_inline_totals.get(p, 0))
            if total > cap:
                bad.append(
                    f"inline tests: {p}: {total} inline #[cfg(test)] lines (allowed {cap}); "
                    f"move new tests to a sibling `*_tests.rs` or `tests.rs`"
                )
            # Also reject a newly added >50-line block inside a baselined file
            if base_inline is not None and len(blocks) > len(base_inline.get(p, [])):
                base_sorted = sorted(base_inline.get(p, []))
                extra = list(blocks)
                for val in base_sorted:
                    if val in extra:
                        extra.remove(val)
                over = [b for b in extra if b > INLINE_LIMIT]
                if over:
                    bad.append(
                        f"inline tests: {p}: newly added inline #[cfg(test)] block has {max(over)} lines "
                        f"(limit {INLINE_LIMIT}); move it to a sibling `*_tests.rs`"
                    )
        else:
            cap = max(INLINE_LIMIT, base_inline_totals.get(p, 0))
            if total > cap:
                bad.append(
                    f"inline tests: {p}: {total} inline #[cfg(test)] lines (limit {cap}); "
                    f"keep inline tests <= {INLINE_LIMIT} lines or move them to a sibling `*_tests.rs`"
                )
    if head_inline_listed is not None:
        for p, n in sorted(head_inline_listed.items()):
            allowed = max(base_inline_listed.get(p, 0), base_inline_totals.get(p, 0))
            if n > allowed:
                bad.append(f"architecture/inline-tests.baseline raised {p}: to {n}, allowed {allowed}")
    active_inline = head_inline_listed if head_inline_listed is not None else base_inline_listed
    for p, cap in sorted(active_inline.items()):
        cur = sum(head_inline.get(p, []))
        if cur < cap:
            bad.append(
                f"tighten architecture/inline-tests.baseline: {p} shrank to {cur} inline #[cfg(test)] lines "
                f"(baseline {cap}); run: python3 -B scripts/arch-ratchet.py --dump-all"
            )

    # 2. #[path] attributes
    allowed_paths = set(base_path_listed) | set(base_paths or ())
    for kind, p, target in sorted(head_paths - allowed_paths):
        bad.append(
            f"#[path] ({kind}): {p} -> {target!r} is disallowed; "
            f"#[path] is allowed only on #[cfg(test)] pointing to sibling `*_tests.rs` or `tests/fixtures/`"
        )
    if head_path_listed is not None:
        for entry in sorted(head_path_listed - allowed_paths):
            bad.append(f"architecture/path-attr.baseline added entry: {' '.join(entry)}")
    active_paths = head_path_listed if head_path_listed is not None else base_path_listed
    for entry in sorted(active_paths - head_paths):
        bad.append(
            f"tighten architecture/path-attr.baseline: removed entry `{' '.join(entry)}` is still listed; "
            f"run: python3 -B scripts/arch-ratchet.py --dump-all"
        )

    # 3. Structural metrics
    for k, n in sorted(head_metrics.items()):
        allowed = max(base_metrics_listed.get(k, 0), (base_metrics or {}).get(k, 0))
        if n > allowed:
            bad.append(f"metric `{k}` rose to {n} (allowed {allowed}): reduce structural debt instead of adding to it")
    if head_metrics_listed is not None:
        for k, n in sorted(head_metrics_listed.items()):
            if k not in head_metrics:
                continue
            allowed = max(base_metrics_listed.get(k, 0), (base_metrics or {}).get(k, 0))
            if n > allowed:
                bad.append(f"architecture/metrics.baseline raised `{k}` to {n} (allowed {allowed})")
    active_metrics = head_metrics_listed if head_metrics_listed is not None else base_metrics_listed
    for k, cap in sorted(active_metrics.items()):
        if k not in head_metrics:
            continue
        cur = head_metrics.get(k, 0)
        if cur < cap:
            bad.append(
                f"tighten architecture/metrics.baseline: `{k}` shrank to {cur} (baseline {cap}); "
                f"run: python3 -B scripts/arch-ratchet.py --dump-all"
            )

    return bad


def self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="arch-ratchet-test-") as tmp:
        root = Path(tmp)
        core = root / "crates/nunchiro-core/src"
        web = root / "web/src"
        tauri = root / "app/src-tauri/src"
        for d in (core / "server", core / "http", core / "sessions", core / "other", web / "wire", tauri):
            d.mkdir(parents=True)

        # Clean baseline tree
        (core / "api.rs").write_text("pub enum Request { Ping, Pong }\n")
        (core / "server.rs").write_text("fn f(r: Request) { match r { Request::Ping => {} _ => {} } }\n")
        (core / "sessions.rs").write_text(
            "pub struct Sessions {\n    pub a: usize,\n    #[cfg(test)]\n    t_only: Map<String, usize>,\n    pub b: usize,\n}\n"
            "impl Sessions {\n    pub fn one(&self) {}\n    fn priv_fn(&self) {}\n}\n"
            "fn m(s: std::sync::Mutex<Sessions>) {}\n"
        )
        (core / "sessions/tests.rs").write_text("fn helper() {}\n#[test]\nfn t1() {}\n")
        (core / "other/mod.rs").write_text(
            "pub fn ok() {}\n"
            "#[cfg(test)]\n#[path = \"mod_tests.rs\"]\nmod tests;\n"
            "#[cfg(test)]\n#[path = \"../../tests/fixtures/home.rs\"]\nmod home;\n"
            "#[cfg(test)]\nmod small {\n" + ("    fn x() {}\n" * 10) + "}\n"
        )
        (web / "api.ts").write_text("export const x = { op: 'ping' };\n")
        (web / "wire/gen.gen.ts").write_text("export const g = { op: 'generated_ignored' };\n")
        (tauri / "main.rs").write_text('fn f() { let _ = json!({"op": "ping"}); }\n')

        inl = scan_inline_tests(root, DEFAULT_SOURCE, DEFAULT_NOT_SOURCE)
        paths = scan_path_attrs(root)
        metrics = scan_metrics(root)

        assert inl == {"crates/nunchiro-core/src/other/mod.rs": [13]}, inl
        assert paths == set(), paths
        assert metrics["r2_legacy_request_variants"] == 2, metrics
        assert metrics["r3_transport_request_refs"] == 1, metrics
        assert metrics["r4_mutex_sessions_refs"] == 1, metrics
        assert metrics["r5_web_op_literals"] == 1, metrics  # *.gen.ts ignored!
        assert metrics["r5_tauri_json_op"] == 1, metrics
        assert metrics["r7_include_str_rs"] == 0, metrics
        assert metrics["r8_sessions_fields"] == 2, metrics
        assert metrics["r8_sessions_visible_methods"] == 1, metrics
        assert metrics["r8_sessions_impl_files"] == 1, metrics
        assert metrics["r11_sessions_tests_external_modules"] == 0, metrics
        assert metrics["r11_sessions_tests_helpers"] == 1, metrics
        assert metrics["r11_sessions_tests_fns"] == 2, metrics

        # Green on clean tree
        inl_base = parse_count_path(format_inline_baseline(inl))
        path_base = parse_path_attr_baseline(format_path_attr_baseline(paths))
        met_base = parse_kv_int(format_metrics_baseline(metrics))
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, met_base, met_base) == []

        # Red: inline test body > 50 lines in unlisted file
        (core / "other/big.rs").write_text("pub fn f() {}\n#[cfg(test)]\nmod t {\n" + ("    fn a() {}\n" * 52) + "}\n")
        inl2 = scan_inline_tests(root, DEFAULT_SOURCE, DEFAULT_NOT_SOURCE)
        bad = evaluate_all(inl2, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, met_base, met_base)
        assert any("inline tests: crates/nunchiro-core/src/other/big.rs" in b for b in bad), bad
        (core / "other/big.rs").unlink()

        # Red: production #[path] and non-conforming test #[path]
        (core / "other/mod.rs").write_text(
            '#[path = "extra.rs"]\nmod extra;\n'
            '#[cfg(test)]\n#[path = "weird.rs"]\nmod weird;\n'
        )
        paths2 = scan_path_attrs(root)
        bad = evaluate_all(inl, inl, inl_base, inl_base, paths2, paths, path_base, path_base, metrics, metrics, met_base, met_base)
        assert len(bad) == 2 and any("prod" in b for b in bad) and any("weird.rs" in b for b in bad), bad

        # Red: qualified Mutex<crate::sessions::Sessions> increments R4 and fails
        (core / "other/qual.rs").write_text("fn q(s: std::sync::Mutex<crate::sessions::Sessions>) {}\n")
        metrics_qual = scan_metrics(root)
        assert metrics_qual["r4_mutex_sessions_refs"] == metrics["r4_mutex_sessions_refs"] + 1, metrics_qual
        bad = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics_qual, metrics, met_base, met_base)
        assert len(bad) == 1 and "r4_mutex_sessions_refs" in bad[0], bad
        (core / "other/qual.rs").unlink()

        # Red: adding a variant to legacy `pub enum Request` increments R2 and fails
        (core / "api.rs").write_text("pub enum Request { Ping, Pong, ExtraLegacyOp }\n")
        metrics_r2 = scan_metrics(root)
        assert metrics_r2["r2_legacy_request_variants"] == metrics["r2_legacy_request_variants"] + 1, metrics_r2
        bad = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics_r2, metrics, met_base, met_base)
        assert len(bad) == 1 and "r2_legacy_request_variants" in bad[0], bad
        (core / "api.rs").write_text("pub enum Request { Ping, Pong }\n")

        # Red: each structural metric rising by 1 fails
        for key in sorted(metrics):
            bumped = dict(metrics)
            bumped[key] += 1
            bad = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, bumped, metrics, met_base, met_base)
            assert len(bad) == 1 and key in bad[0], (key, bad)

        # Tighten-on-shrink: shrinking metric, inline baseline, or path-attr without re-dumping fails; re-dumping passes
        shrunk_m = dict(metrics)
        shrunk_m["r4_mutex_sessions_refs"] -= 1
        bad = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, shrunk_m, metrics, met_base, met_base)
        assert len(bad) == 1 and "tighten architecture/metrics.baseline" in bad[0] and "--dump-all" in bad[0], bad
        tight_m_base = dict(met_base)
        tight_m_base["r4_mutex_sessions_refs"] -= 1
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, shrunk_m, metrics, met_base, tight_m_base) == []

        stale_inl = {"crates/nunchiro-core/src/other/mod.rs": 60}
        bad = evaluate_all(inl, inl, stale_inl, stale_inl, paths, paths, path_base, path_base, metrics, metrics, met_base, met_base)
        assert len(bad) == 1 and "tighten architecture/inline-tests.baseline" in bad[0], bad
        assert evaluate_all(inl, inl, stale_inl, {}, paths, paths, path_base, path_base, metrics, metrics, met_base, met_base) == []

        stale_path = {("prod", "crates/nunchiro-core/src/other/mod.rs", "extra.rs")}
        bad = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, stale_path, stale_path, metrics, metrics, met_base, met_base)
        assert len(bad) == 1 and "tighten architecture/path-attr.baseline" in bad[0], bad
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, stale_path, set(), metrics, metrics, met_base, met_base) == []

        # Forward-compat: a newer PR's baseline may list a metric key the base scanner does not measure yet,
        # while every known metric key remains strictly enforced.
        future_m_base = dict(met_base)
        future_m_base["r99_future_metric"] = 242
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, met_base, future_m_base) == []
        bumped_known = dict(future_m_base)
        bumped_known["r4_mutex_sessions_refs"] += 1
        bad_future = evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, met_base, bumped_known)
        assert any("raised `r4_mutex_sessions_refs`" in b for b in bad_future) and not any("r99_future_metric" in b for b in bad_future), bad_future

        # R1 registration tax: <= 3 files clean, 4 files warns
        base_api = "pub enum Request { Ping }\n"
        (core / "api.rs").write_text("pub enum Request { Ping, NewOp }\n")
        for idx in range(3):
            (core / f"other/u{idx}.rs").write_text("fn f(r: Request) { let _ = Request::NewOp; }\n")
        assert r1_warnings(root, base_api, DEFAULT_SOURCE, DEFAULT_NOT_SOURCE) == []
        (core / "other/u3.rs").write_text("fn f(r: Request) { let _ = Request::NewOp; }\n")
        warns = r1_warnings(root, base_api, DEFAULT_SOURCE, DEFAULT_NOT_SOURCE)
        assert len(warns) == 1 and "Request::NewOp" in warns[0], warns

        # Unknown baseline metric keys (from newer HEAD scripts) are tolerated cleanly by evaluate_all
        with_unknown = dict(met_base)
        with_unknown["future_metric_not_in_scanner"] = 999
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, met_base, with_unknown) == []
        assert evaluate_all(inl, inl, inl_base, inl_base, paths, paths, path_base, path_base, metrics, metrics, with_unknown, None) == []

        # R2 parser hardening: raw idents, leading underscore, lowercase, discriminants, nested `[...]` attrs,
        # c"..." / cr#"..."# literals, nested `mod dummy { pub enum Request }`, and `pub(crate) enum Request<'a>`
        assert extract_request_variants("pub enum Request { Ping, r#Type }") == {"Ping", "Type"}
        assert extract_request_variants("pub enum Request { Ping, _Hidden }") == {"Ping", "_Hidden"}
        assert extract_request_variants("pub enum Request { Ping, sneaky }") == {"Ping", "sneaky"}
        assert extract_request_variants("pub enum Request { Ping = 1, Pong = 2 }") == {"Ping", "Pong"}
        assert extract_request_variants(
            'pub enum Request { Ping, #[doc(alias = ["x"])] #[schemars(extend("x" = [1, 2]))] Hidden { a: u8 } }'
        ) == {"Ping", "Hidden"}
        assert extract_request_variants(
            'const C1: &std::ffi::CStr = c"}\\"" ;\nconst C2: &std::ffi::CStr = cr#""}"#;\npub enum Request { Ping, Pong }'
        ) == {"Ping", "Pong"}
        assert extract_request_variants(
            "mod dummy { pub enum Request { Fake } }\npub enum Request { Real1, Real2 }"
        ) == {"Real1", "Real2"}
        assert extract_request_variants(
            "pub(crate) enum Request<'a> { Ping(&'a str), Pong }"
        ) == {"Ping", "Pong"}

        # R2 scans all files under crates/nunchiro-core/src, not only api.rs
        (core / "api.rs").write_text("pub enum Request { Ping, Pong }\n")
        (core / "other/extra_req.rs").write_text("pub(crate) enum Request<'a> { Extra(&'a str) }\n")
        assert scan_request_variants(root) == {"Ping", "Pong", "Extra"}
        (core / "other/extra_req.rs").unlink()

        # Fail closed on 0-variant Request enum or unparseable/duplicate entries
        for bad_src in [
            "pub enum Request { }",
            "pub enum Request { Ping, #[doc = \"x\"], }",
            "pub enum Request { Ping, 123Bad }",
            "pub enum Request { Ping, Foo Bar }",
            "pub enum Request { Ping, Ping }",
        ]:
            raised = False
            try:
                extract_request_variants(bad_src)
            except ValueError:
                raised = True
            assert raised, f"expected fail-closed ValueError for: {bad_src!r}"


def main() -> int:
    ap = argparse.ArgumentParser(description="Check or dump architecture ratchets (inline tests, #[path], metrics, R1).")
    ap.add_argument("--self-test", action="store_true", help="Run accept/reject fixture self-tests")
    ap.add_argument("--dump-all", action="store_true", help="Write architecture/{inline-tests,path-attr,metrics}.baseline")
    ap.add_argument("--check", action="store_true", help="Check repository against baselines (default)")
    ap.add_argument("--base-dir", type=Path, default=None, help="Extracted base commit tree for comparison")
    ap.add_argument("--base-ref", type=str, default=None, help="Git base ref for R1 report-only check")
    ap.add_argument("root", nargs="?", type=Path, default=Path("."), help="Repository root")
    args = ap.parse_args()

    if args.self_test:
        self_test()
        print("arch-ratchet: self-test ok")
        return 0

    root = args.root
    source_re, not_source_re = load_source_filters(Path(__file__).resolve().parent)

    head_inline = scan_inline_tests(root, source_re, not_source_re)
    head_paths = scan_path_attrs(root)
    try:
        head_metrics = scan_metrics(root)
    except ValueError as exc:
        print(f"arch-ratchet: {exc}", file=sys.stderr)
        return 2

    if args.dump_all:
        arch = root / "architecture"
        arch.mkdir(parents=True, exist_ok=True)
        (arch / "inline-tests.baseline").write_text(format_inline_baseline(head_inline), encoding="utf-8")
        (arch / "path-attr.baseline").write_text(format_path_attr_baseline(head_paths), encoding="utf-8")
        (arch / "metrics.baseline").write_text(format_metrics_baseline(head_metrics), encoding="utf-8")
        print(
            f"arch-ratchet: wrote baselines "
            f"(inline>50={sum(1 for b in head_inline.values() if sum(b) > INLINE_LIMIT)}, "
            f"path-attr={len(head_paths)}, metrics={len(head_metrics)})"
        )
        return 0

    base_root = args.base_dir or root
    arch_base = base_root / "architecture"
    arch_head = root / "architecture"
    for name in ("inline-tests.baseline", "path-attr.baseline", "metrics.baseline"):
        if not (arch_base / name).is_file():
            print(f"arch-ratchet: missing {arch_base / name}", file=sys.stderr)
            return 2

    base_inline = scan_inline_tests(args.base_dir, source_re, not_source_re) if args.base_dir else None
    base_paths = scan_path_attrs(args.base_dir) if args.base_dir else None
    base_metrics = scan_metrics(args.base_dir) if args.base_dir else None

    base_inline_listed = parse_count_path((arch_base / "inline-tests.baseline").read_text(encoding="utf-8"))
    base_path_listed = parse_path_attr_baseline((arch_base / "path-attr.baseline").read_text(encoding="utf-8"))
    base_metrics_listed = parse_kv_int((arch_base / "metrics.baseline").read_text(encoding="utf-8"))

    head_inline_listed = parse_count_path((arch_head / "inline-tests.baseline").read_text(encoding="utf-8")) if args.base_dir and (arch_head / "inline-tests.baseline").is_file() else None
    head_path_listed = parse_path_attr_baseline((arch_head / "path-attr.baseline").read_text(encoding="utf-8")) if args.base_dir and (arch_head / "path-attr.baseline").is_file() else None
    head_metrics_listed = parse_kv_int((arch_head / "metrics.baseline").read_text(encoding="utf-8")) if args.base_dir and (arch_head / "metrics.baseline").is_file() else None

    bad = evaluate_all(
        head_inline, base_inline, base_inline_listed, head_inline_listed,
        head_paths, base_paths, base_path_listed, head_path_listed,
        head_metrics, base_metrics, base_metrics_listed, head_metrics_listed,
    )

    # R1 registration tax (report-only warning)
    base_api_text = None
    if args.base_dir and (args.base_dir / "crates/nunchiro-core/src/api.rs").is_file():
        base_api_text = (args.base_dir / "crates/nunchiro-core/src/api.rs").read_text(encoding="utf-8", errors="replace")
    elif args.base_ref:
        r = subprocess.run(["git", "-C", str(root), "show", f"{args.base_ref}:crates/nunchiro-core/src/api.rs"], capture_output=True, text=True)
        if r.returncode == 0:
            base_api_text = r.stdout
    for w in r1_warnings(root, base_api_text, source_re, not_source_re):
        print(f"arch-ratchet: warning: {w}")

    if bad:
        for b in bad:
            print(f"arch-ratchet: {b}", file=sys.stderr)
        return 1
    print(
        f"arch-ratchet: ok (inline>50={sum(1 for b in head_inline.values() if sum(b) > INLINE_LIMIT)}, "
        f"path-attr={len(head_paths)}, metrics={len(head_metrics)})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
