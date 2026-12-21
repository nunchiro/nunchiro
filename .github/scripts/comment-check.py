#!/usr/bin/env python3
"""comment-check: refuse added comments that carry process labels, sync promises, long blocks or too much text.

Project comment ratchet; default keep-list: upstream traps, SAFETY:, bounded shortcuts, licences, public API docs.
Known limit: a comment marker inside a multi-line string or a regex literal is misread.
Exit 0 pass, 1 findings, 2 the check itself broke.
"""
import argparse
import io
import re
import subprocess
import sys
import tokenize
from pathlib import Path

C_LIKE = {".rs": "rust", ".swift": "swift", ".ts": "js", ".tsx": "js", ".js": "js", ".jsx": "js", ".mjs": "js", ".cjs": "js"}
HASH = {".py", ".sh", ".bash", ".zsh"}
BASELINE = ".agents/comment-baseline.tsv"
FLOOR, SHARE, BLOCK, PUBLIC_DOC = 160, 10, 2, 5

LABELS = [  # (pattern, allowed beside a URL or the word "upstream")
    (r"\b(?:tickets?|issues?|needs|look|round)\s+#?\d+\b", True),
    (r"(?<![\w&#])#\d+\b", True),
    (r"\bV\d+[a-z]?(?:\.\d+)?-\d+[a-z]?\b", False),
    (r"\bowner\s+\d\d?-\d\d\b", False),
    (r"(?<![\"'`\w-])20\d\d-\d\d-\d\d(?![\"'`\w])", False),
    (r"\bas before\b|(?<!\b(?:is|be) )(?<!\b(?:are|was|not) )(?<!\b(?:were|been) )(?<!\b(?:never|being) )\bused to\b", False),
]
LABELS = [(re.compile(p, re.I), outside_ok) for p, outside_ok in LABELS]
SYNC = re.compile(r"\b(?:keep|kept|stays?)\s+(?:\w+\s+)?in sync\b|\bin sync with\b|\bmirror of\b|\bin step with\b"
                  r"|(?:^|[:;.(]\s*)(?:an?\s+|the\s+)?copy of\b|\bmust match\b(?=.*(?:`|::|\.\w{2,5}\b))", re.I)
STRONG = re.compile(r"\b(?:never|must)\b", re.I)
SHORTCUT = re.compile(r"\bshortcut:", re.I)
SHORTCUT_LEAD = re.compile(r"^shortcut:\s*\S", re.I)
SHORTCUT_TRIGGER = re.compile(r";|\b(?:when|until|past|before|after|once|under|over|above|below|limit|upgrade|replace)\b|https?://", re.I)
SUPPRESS = re.compile(r"eslint-disable|#\s*noqa|shellcheck\s+disable|swiftlint:disable|@ts-ignore|@ts-expect-error|(?i:\bshortcut:)")
ALLOW_ATTR = re.compile(r"#!?\[allow\(")
URL = re.compile(r"https?://\S+")
UPSTREAM = re.compile(r"\bupstream\b", re.I)
LICENCE = re.compile(r"spdx-license|copyright\s*(?:\(c\)|©|\d{4})|licen[cs]ed under|\b(?:ported|adapted|vendored) from\b", re.I)
PUBLIC_ITEM = re.compile(r"(?:pub|export|public|open)\s")
ATTRIBUTE = re.compile(r"(?:#!?\[.*\]|@[\w.]+(?:\(.*\))?)$")
RUST_CHAR = re.compile(r"'(?:\\[^']+|[^\\'])'")
MARKERS = "/*!#\"' \t"


def string_end(line, i):
    j = i + 1
    while j < len(line) and line[j] != line[i]:
        j += 2 if line[j] == "\\" else 1
    return j + 1


def scan_c(lines, lang):
    quotes = "\"'`" if lang == "js" else '"'
    out, in_block, block_kind = [], False, ""
    for line in lines:
        code, com, i, kind = "", "", 0, block_kind if in_block else ""
        while i < len(line):
            if in_block:
                end = line.find("*/", i)
                stop = len(line) if end < 0 else end + 2
                com, i, in_block = com + line[i:stop], stop, end < 0
            elif line.startswith("//", i):
                head = line[i:i + 4]
                kind = "pubdoc" if head.startswith("//!") else "doc" if head.startswith("///") and head != "////" else ""
                com, i = com + line[i:], len(line)
            elif line.startswith("/*", i):
                head = line[i:i + 4]
                block_kind = "pubdoc" if head.startswith("/*!") else "doc" if head.startswith("/**") and head not in ("/***", "/**/") else ""
                com, i, in_block, kind = com + "/*", i + 2, True, block_kind
            elif line[i] in quotes:
                end = string_end(line, i)
                code, i = code + line[i:end], end
            elif lang == "rust" and (char := RUST_CHAR.match(line, i)):
                code, i = code + char.group(), char.end()
            else:
                code, i = code + line[i], i + 1
        out.append((code.strip(), com.strip(), kind if com.strip() else ""))
    return out


def scan_hash(lines):
    out = []
    for n, line in enumerate(lines):
        code, com, i = "", "", 0
        while i < len(line):
            if line[i] == "#" and (i == 0 or line[i - 1].isspace()) and not (n == 0 and line.startswith("#!")):
                com, i = line[i:], len(line)
            elif line[i] in "\"'":
                end = string_end(line, i)
                code, i = code + line[i:end], end
            else:
                code, i = code + line[i], i + 1
        out.append((code.strip(), com.strip(), ""))
    return out


def scan_py(text, lines):
    """Comments from the tokenizer; a string that is a whole statement counts as a comment (a docstring)."""
    try:
        toks = list(tokenize.generate_tokens(io.StringIO(text).readline))
    except (tokenize.TokenError, SyntaxError):
        return scan_hash(lines)
    out = [(line.strip(), "", "") for line in lines]
    for t in toks:
        if t.type == tokenize.COMMENT and not (t.start[0] == 1 and t.string.startswith("#!")):
            out[t.start[0] - 1] = (lines[t.start[0] - 1][:t.start[1]].strip(), t.string, "")
    sig = [t for t in toks if t.type not in (tokenize.COMMENT, tokenize.NL)]
    prev, header = None, None
    for k, t in enumerate(sig):
        if t.type in (tokenize.INDENT, tokenize.DEDENT):
            prev = t.type
            continue
        if prev in (None, tokenize.NEWLINE, tokenize.INDENT, tokenize.DEDENT):
            if t.type == tokenize.STRING and sig[k + 1].type in (tokenize.NEWLINE, tokenize.ENDMARKER):
                owner = "" if prev is None else header if prev == tokenize.INDENT else None
                kind = "doc" if owner is None or owner.startswith("_") else "pubdoc"
                for row in range(t.start[0], t.end[0] + 1):
                    out[row - 1] = ("", lines[row - 1].strip(), kind)
            else:
                words = [x.string for x in sig[k:k + 3]] + ["", ""]
                header = words[1] if words[0] in ("def", "class") else words[2] if words[:2] == ["async", "def"] else None
        prev = t.type
    return out


def scan(text, path):
    """One (code, comment, kind) per line, or None for a language this check does not read."""
    ext, lines = Path(path).suffix, text.split("\n")
    if ext in C_LIKE:
        return scan_c(lines, C_LIKE[ext])
    if ext == ".py":
        return scan_py(text, lines)
    return scan_hash(lines) if ext in HASH else None


def blocks(recs):
    """Runs of comment-only lines; a blank line inside a docstring stays in its run."""
    run = []
    for n, (code, com, kind) in enumerate(recs + [("end", "", "")]):
        if not code and (com or (kind and run)):
            run.append(n)
        elif run:
            yield run
            run = []


def block_limit(recs, run):
    """None for a licence or SAFETY block, else the most lines the block may have."""
    text = " ".join(recs[n][1] for n in run)
    if LICENCE.search(text) or "SAFETY:" in text:
        return None
    kinds = {recs[n][2] for n in run}
    after = next((code for code, _, _ in recs[run[-1] + 1:] if code and not ATTRIBUTE.match(code)), "")
    public = kinds == {"pubdoc"} or (kinds == {"doc"} and PUBLIC_ITEM.match(after))
    return PUBLIC_DOC if public else BLOCK


def licence_rows(recs):
    return {n for run in blocks(recs) if LICENCE.search(" ".join(recs[n][1] for n in run)) for n in run}


def comment_chars(recs, rows=None):
    skip = licence_rows(recs)
    return sum(len(recs[n][1]) for n in (range(len(recs)) if rows is None else rows) if n not in skip)


def suppressions(recs):
    return sum(len(SUPPRESS.findall(com)) + bool(ALLOW_ATTR.match(code)) for code, com, _ in recs)


def git(repo, *args):
    p = subprocess.run(["git", "-C", str(repo), "-c", "core.quotepath=off", *args], capture_output=True)
    if p.returncode:
        raise RuntimeError(f"git {args[0]} failed: {p.stderr.decode(errors='replace').strip()[:200]}")
    return p.stdout.decode(errors="replace")


def read(repo, rev, path):
    """File text from the working tree (rev None), the index (rev "") or a commit."""
    if rev is not None:
        return git(repo, "show", f"{rev}:{path}")
    f = Path(repo) / path
    return f.read_bytes().decode(errors="replace") if f.is_file() and not f.is_symlink() else ""


def changes(repo, diff_args):
    """{new path: (old path or None, added line numbers)} from a zero-context diff."""
    out, old, added, left = {}, None, None, 0
    diff = git(repo, "diff", "-M", "--unified=0", "--no-color", "--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/", *diff_args)
    for line in diff.split("\n"):
        if left and line[:1] in ("+", "-"):
            left -= 1
        elif line.startswith("--- "):
            old = None if line[4:] == "/dev/null" else line[6:]
        elif line.startswith("+++ "):
            added = None if line[4:] == "/dev/null" else out.setdefault(line[6:], (old, set()))[1]
        elif line.startswith("@@") and added is not None:
            m = re.match(r"@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))?", line)
            gone, start, count = int(m[1] or 1), int(m[2]), int(m[3] or 1)
            added.update(range(start, start + count))
            left = gone + count
    return out


def line_findings(com):
    """(level, message) for one added comment line."""
    text, outside = URL.sub("", com), bool(URL.search(com) or UPSTREAM.search(com))
    for pattern, outside_ok in LABELS:
        m = pattern.search(text)
        if m and not (outside and outside_ok):
            yield "FAIL", f'process label "{m.group()}": say it in the commit message'
            break
    stripped = text.lstrip(MARKERS)
    if SHORTCUT.search(text):
        if not SHORTCUT_LEAD.match(stripped) or not SHORTCUT_TRIGGER.search(stripped):
            yield "FAIL", 'shortcut: must lead the comment and name its limit and when to upgrade'
    m = SYNC.search(stripped)
    if m:
        yield "FAIL", f'sync phrase "{m.group().strip(" :;.(")}": generate or share one source'
    elif STRONG.search(text):
        yield "WARN", f'"{STRONG.search(text).group()}": name the test that pins it'


def check(repo, files, new_rev, old_rev, mode, baseline):
    """Findings as (level, path, line, message) for {path: (old path, added lines or None for all)}."""
    finds, total_code, total_com, worst = [], 0, 0, (0, "", 1)
    for path, (old, added) in sorted(files.items()):
        recs = scan(read(repo, new_rev, path), path)
        if recs is None:
            continue
        rows = sorted(n - 1 for n in (range(1, len(recs) + 1) if added is None else added) if n <= len(recs))
        touched = set(rows)
        commented = [n for n in rows if recs[n][1]]
        first = commented[0] + 1 if commented else 1
        for n in commented:
            finds += [(level, path, n + 1, message) for level, message in line_findings(recs[n][1])]
        for run in blocks(recs):
            limit, size = block_limit(recs, run), sum(bool(recs[n][1].strip(MARKERS)) for n in run)
            hit = [n for n in run if n in touched]
            if hit and limit and size > limit:
                finds.append(("WARN" if mode == "ratchet" else "FAIL", path, hit[0] + 1, f"comment block of {size} lines (limit {limit}): "
                              "keep one line of why; put the rest in a name, a type, a test or the commit message"))
        com, code = comment_chars(recs, rows), sum(len(recs[n][0]) for n in rows)
        row = baseline.get(path) or baseline.get(old)
        if mode == "new":
            total_code, total_com, worst = total_code + code, total_com + com, max(worst, (com, path, first))
        elif row and comment_chars(recs) > row[0]:
            finds.append(("FAIL", path, first, f"comment characters {comment_chars(recs)} > baseline {row[0]}: cut comment text in this file before adding more"))
        elif not row and com > max(FLOOR, code // SHARE):
            finds.append(("FAIL", path, first, f"added comment characters {com} > budget {max(FLOOR, code // SHARE)} "
                          f"({SHARE} % of the added code, floor {FLOOR}): say it with a name, a type or a test"))
        allowed = row[1] if row else suppressions(scan(read(repo, old_rev, old), old) or []) if old else 0
        if suppressions(recs) > allowed:
            marked = [n for n in rows if SUPPRESS.search(recs[n][1]) or ALLOW_ATTR.match(recs[n][0])]
            finds.append(("FAIL", path, marked[0] + 1 if marked else first, f"suppression markers {suppressions(recs)} > {allowed}: "
                          "fix what the tool reports; a suppression that stays needs the reviewer's yes"))
    budget = max(FLOOR, total_code // SHARE)
    if total_com > budget:
        finds.append(("FAIL", worst[1], worst[2], f"added comment characters {total_com} > budget {budget} ({SHARE} % of the added code, "
                      f"floor {FLOOR}) for this change, most in this file: say it with a name, a type or a test"))
    return finds


def read_baseline(path):
    if not path.is_file():
        raise RuntimeError(f"no baseline at {path}: run --write-baseline once and commit it")
    rows = (line.split("\t") for line in path.read_text().splitlines() if line and not line.startswith("#"))
    return {name: (int(chars), int(marks)) for name, chars, marks in rows}


def write_baseline(repo, path):
    rows = []
    for name in git(repo, "ls-files", "-z").split("\0"):
        recs = scan(read(repo, None, name), name) if name else None
        if recs and (comment_chars(recs) or suppressions(recs)):
            rows.append(f"{name}\t{comment_chars(recs)}\t{suppressions(recs)}")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(["# path\tcomment characters\tsuppression markers", *rows]) + "\n")
    print(f"comment-check: wrote {len(rows)} files to {path}")


def main(argv):
    ap = argparse.ArgumentParser(prog="comment-check", description=__doc__.split("\n")[0])
    ap.add_argument("--base", help="check the working tree against the merge-base with this ref (default origin/main, else main)")
    ap.add_argument("--staged", action="store_true", help="check the staged change instead (commit gate)")
    ap.add_argument("--mode", choices=("new", "ratchet"), default="new", help="new: budget per change; ratchet: no file above its baseline")
    ap.add_argument("--warn-only", action="store_true", help="print every finding and exit 0")
    ap.add_argument("--write-baseline", action="store_true", help="write the baseline from the tracked files and stop")
    ap.add_argument("--baseline", help=f"baseline file (default {BASELINE} in the repository)")
    a = ap.parse_args(argv)
    repo = Path(git(".", "rev-parse", "--show-toplevel").strip())
    baseline_path = Path(a.baseline) if a.baseline else repo / BASELINE
    if a.write_baseline:
        write_baseline(repo, baseline_path)
        return 0
    if a.staged:
        files, new_rev, old_rev = changes(repo, ["--cached"]), "", "HEAD"
    else:
        refs = [a.base] if a.base else ["origin/main", "main"]
        found = [r for r in refs if subprocess.run(["git", "-C", str(repo), "rev-parse", "-q", "--verify", r + "^{commit}"], capture_output=True).returncode == 0]
        if not found:
            raise RuntimeError(f"no base ref among {refs}: pass --base")
        new_rev, old_rev = None, git(repo, "merge-base", found[0], "HEAD").strip()
        files = changes(repo, [old_rev])
        files.update({name: (None, None) for name in git(repo, "ls-files", "--others", "--exclude-standard", "-z").split("\0") if name})
    finds = check(repo, files, new_rev, old_rev, a.mode, read_baseline(baseline_path) if a.mode == "ratchet" else {})
    for level, path, line, message in finds:
        print(f"{level} {path}:{line}: {message}")
    fails = sum(level == "FAIL" for level, *_ in finds)
    print(f"comment-check ({a.mode}): {fails} fail, {len(finds) - fails} warn")
    return 1 if fails and not a.warn_only else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Exception as error:
        print(f"comment-check: the check itself broke ({type(error).__name__}: {error}); this is not a pass", file=sys.stderr)
        sys.exit(2)
