#!/usr/bin/env python3
"""Function size count for the ratchet (.github/scripts/ratchets.py): every Rust function in source (the scorecard's
SOURCE/NOT_SOURCE, `#[cfg(test)]` code left out) with more than 100 code lines, as `<lines> <path>::<Type>::<name>`
for methods inside `impl`/`trait` blocks and `<lines> <path>::<name>` for free functions.

Code lines are clippy::too_many_lines' kind: lines from the function's `{` to its `}` that hold code, not blank and
not only a comment. Peer: clippy's too_many_lines (100), which runs only with a build; this one runs in the
pull-request lint job, which has no build. Usage: fn-sizes.py [--all] [root]; prints one line per function over 100
lines, longest first; with --all, every function with its count (the ratchet reads whether a function still exists).
"""
import re
import subprocess
import sys
from pathlib import Path

LIMIT = 100
FN = re.compile(r"\bfn\s+([A-Za-z_]\w*)")
IMPL_OR_TRAIT = re.compile(r"\b(impl|trait)\b")
RAW = re.compile(r'b?r(#*)"')
CHAR = re.compile(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'")


def code(src):
    """The text with comments, strings and char literals blanked to spaces (newlines kept), so braces and `fn` count
    only in code. Handles nested block comments, raw strings r#"…"# and byte strings."""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i)); i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j): depth += 1; j += 2
                elif src.startswith("*/", j): depth -= 1; j += 2
                else: j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j])); i = j
        elif c in "br" and (m := RAW.match(src, i)) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            close = '"' + m.group(1)
            j = src.find(close, m.end())
            j = n if j < 0 else j + len(close)
            out.append(re.sub(r"[^\n]", " ", src[i:j])); i = j
        elif c == '"' or (c == "b" and src.startswith('b"', i) and (i == 0 or not src[i - 1].isalnum())):
            j = i + (2 if c == "b" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            j += 1
            out.append(re.sub(r"[^\n]", " ", src[i:j])); i = j
        elif c == "'" and (m := CHAR.match(src, i)):
            out.append(" " * (m.end() - i)); i = m.end()
        else:
            out.append(c); i += 1
    return "".join(out)


def _strip_angles(text):
    """Remove balanced `<...>` generic lists so the owner type name stands out."""
    out, depth = [], 0
    for ch in text:
        if ch == "<":
            depth += 1
        elif ch == ">":
            if depth:
                depth -= 1
        elif depth == 0:
            out.append(ch)
    return "".join(out)


def _owner_type(kind, header):
    """Extract owner type identifier from an `impl ...` or `trait ...` header (text before `{`)."""
    head = re.split(r"\bwhere\b", header, maxsplit=1)[0]
    head = _strip_angles(head)
    if kind == "trait":
        m = re.search(r"\btrait\s+([A-Za-z_]\w*)", head)
        return m.group(1) if m else None
    # `impl ... Trait for Type` -> take the target after the last `for`; otherwise after `impl`
    parts = re.split(r"\bfor\b", head)
    target = parts[-1] if len(parts) > 1 else re.sub(r"^\s*(?:unsafe\s+)?impl\b", "", head)
    # Ignore `dyn` / `mut` / `const` qualifiers; take the last path identifier of the target type
    ids = [w for w in re.findall(r"[A-Za-z_]\w*", target) if w not in ("dyn", "mut", "const", "ref", "impl")]
    return ids[-1] if ids else None


def functions(text):
    """(qualified_name, code lines) of every function with a body, outside `#[cfg(test)]` modules.
    `qualified_name` is `Type::name` inside an `impl`/`trait` block, or `name` for a free function."""
    clean, raw = code(text), text.split("\n")
    lines = clean.split("\n")
    found = []
    tests = {k for k, l in enumerate(raw) if "#[cfg(test)]" in l and "#[cfg(test)]" in lines[k]}
    pos = 0
    starts = []
    for l in lines:
        starts.append(pos); pos += len(l) + 1

    def line_of(p):
        lo, hi = 0, len(starts) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if starts[mid] <= p: lo = mid
            else: hi = mid - 1
        return lo

    def close(p):
        depth = 0
        for q in range(p, len(clean)):
            if clean[q] == "{": depth += 1
            elif clean[q] == "}":
                depth -= 1
                if depth == 0: return q
        return len(clean) - 1

    hidden = []
    for t in tests:
        b = clean.find("{", starts[t])
        semi = clean.find(";", starts[t])
        if b >= 0 and (semi < 0 or b < semi): hidden.append((starts[t], close(b)))

    # Map every `impl`/`trait` block span `(open_brace, close_brace, owner)` so each `fn` gets its innermost owner
    owners = []
    for m in IMPL_OR_TRAIT.finditer(clean):
        if any(a <= m.start() <= b for a, b in hidden):
            continue
        # Ignore `impl Trait` inside function parameters/return types (preceded by `:`, `->`, `(`, `,`, `<`)
        prev = clean[:m.start()].rstrip()
        if prev and prev[-1] in (":", ">", "(", ",", "<", "+", "="):
            continue
        q, nest = m.end(), 0
        while q < len(clean) and (nest or clean[q] not in "{;"):
            nest += {"(": 1, "[": 1, ")": -1, "]": -1}.get(clean[q], 0)
            q += 1
        if q < len(clean) and clean[q] == "{":
            owner = _owner_type(m.group(1), clean[m.start():q])
            if owner:
                owners.append((q, close(q), owner))

    def owner_at(pos_idx):
        best = None
        for a, b, name in owners:
            if a < pos_idx < b:
                if best is None or (b - a) < (best[1] - best[0]):
                    best = (a, b, name)
        return best[2] if best else None

    for m in FN.finditer(clean):
        if any(a <= m.start() <= b for a, b in hidden): continue
        q, nest = m.end(), 0
        while q < len(clean) and (nest or clean[q] not in "{;"):
            nest += {"(": 1, "[": 1, ")": -1, "]": -1}.get(clean[q], 0)
            q += 1
        if q >= len(clean) or clean[q] == ";": continue  # a declaration, no body
        end = close(q)
        first, last = line_of(q), line_of(end)
        n = sum(1 for l in lines[first:last + 1] if l.strip())
        owner = owner_at(m.start())
        qname = f"{owner}::{m.group(1)}" if owner else m.group(1)
        found.append((qname, n))
    return found


def self_test():
    body = "\n".join(f"    let x{k} = {k};" for k in range(3))
    src = (f'fn a() {{\n{body}\n    // only a comment\n\n    let s = "}} fn b() {{";\n    let r = r#"{{"#;\n    let c = \'{{\';\n}}\n'
           "fn decl();\n#[cfg(test)]\nmod tests {\n    fn t() {\n        x();\n    }\n}\n")
    got = dict(functions(src))
    assert got == {"a": 8}, got  # 3 lets + string + raw + char lines + the two brace lines; comment, blank, test fn out
    long = "\n".join("    x();" for _ in range(3))
    got = dict(functions(f"// like #[cfg(test)] items\nfn arr(x: [u8; 4]) -> [u8; 4] {{\n{long}\n}}\n#[cfg(test)]\nfn t() {{\n{long}\n}}\n"))
    assert got == {"arr": 5}, got  # a ; in the signature is no declaration; a #[cfg(test)] in a comment hides nothing
    # Same method name on two different types in one file produces distinct `Type::name` keys (no collision)
    methods = (
        "struct Alpha;\nstruct Beta;\n"
        f"impl Alpha {{\n    fn run(&self) {{\n{long}\n    }}\n}}\n"
        f"impl<T: Clone> Beta<T> where T: Send {{\n    fn run(&self) {{\n{long}\n        y();\n    }}\n}}\n"
        f"impl std::fmt::Display for Alpha {{\n    fn fmt(&self) {{\n{long}\n    }}\n}}\n"
        f"fn take(x: impl Clone) -> impl Copy {{\n{long}\n}}\n"
    )
    got = dict(functions(methods))
    assert got == {"Alpha::run": 5, "Beta::run": 6, "Alpha::fmt": 5, "take": 5}, got


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test(); print("fn-sizes: self-test ok"); return
    args = sys.argv[1:]
    every = args[:1] == ["--all"]
    args = args[1:] if every else args
    root = Path(args[0] if args else ".")
    # the scorecard next to this copy of the script (the base commit's in CI), never the tree under count: a pull
    # request must not change which files the rule reads
    sys.path.insert(0, str(Path(__file__).resolve().parent / "measure"))
    from scorecard import SOURCE, NOT_SOURCE
    ls = subprocess.run(["git", "-C", str(root), "ls-files", "*.rs"], capture_output=True, text=True)
    files = ls.stdout.split() if ls.returncode == 0 else []
    if not files:  # a tree from `git archive` (the ratchet's base) is no repository: walk it
        files = [str(p.relative_to(root)) for p in root.rglob("*.rs")]
    rows = {}
    for p in files:
        if not SOURCE.search(p) or NOT_SOURCE.search(p) or not (root / p).is_file(): continue
        for name, n in functions((root / p).read_text(errors="replace")):
            key = f"{p}::{name}"
            if n > LIMIT or every: rows[key] = max(rows.get(key, 0), n)
    for key, n in sorted(rows.items(), key=lambda r: (-r[1], r[0])):
        print(n, key)


if __name__ == "__main__":
    main()
