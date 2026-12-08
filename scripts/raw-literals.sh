#!/bin/sh
# Raw-literal ratchet counts (FIDELITY residue, ticket 63): per file under web/src (or $1), one "kind path count" line
# for raw hex colours (hex), colour functions rgb(, rgba(, hsl( and hsla( (col), font-size px (fs), em (fsem) and rem (fsrem) values, border-radius px values and box-shadow
# literals. tokens.css is the one place those live and is skipped. Text patterns only; this also sees a literal
# assigned in code (`el.style.fontSize = '13px'`, a hex inside a template string).
# shortcut: a value assembled from variables (`${n}px`, `fontSize: size`) has no literal in the text and is not
# counted; upgrade to a TS-AST or computed-style scan if such a value starts to carry design values.
# shortcut: a bare TS `borderRadius: 0.5` (leading zero, no unit) is not counted, while CSS `border-radius: 0.5px` and
# `fontSize: 0.5` are; upgrade when a design value below 1px, such as a hairline radius, needs a token.
# shortcut: `col` counts the four function names in text (a comment or string that spells one counts too), and a colour
# function assembled from parts (`${fn}(...)`) is not seen; upgrade to a CSS/TS parse if either starts to matter.
set -u
src=${1:-$(cd "$(dirname "$0")/.." && pwd)/web/src}
[ -d "$src" ] || exit 2
exec python3 -I - "$src" <<'PY'
import os, re, sys

root = sys.argv[1]
SP = r"[ \t\r\f\v]"
HEX_SKIP = re.compile(r"\{" + SP + r"*$")
HEX = re.compile(r"[:(,` '\"]#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b")
COL = re.compile(r"(?:^|[^a-zA-Z0-9_-])(?:rgba?|hsla?)\(", re.IGNORECASE)
FS = re.compile(r"(?:font-size" + SP + r"*:|fontSize['\"]?" + SP + r"*[:=])" + SP + r"*['\"]?[0-9.]*[1-9][0-9.]*([a-z%]*)")
RAD = re.compile(r"(?:border(?:-[a-z]+)*-radius" + SP + r"*:[^;}]*[1-9][0-9.]*px|borderRadius['\"]?" + SP + r"*[:=]" + SP + r"*['\"]?[1-9])")
SH_LINE = re.compile(r"(?:box-shadow|boxShadow)['\"]?" + SP + r"*[:=]")
SH_OK = re.compile(r"(?:box-shadow|boxShadow)['\"]?" + SP + r"*[:=]" + SP + r"*['\"]?(?:none|var\(--[a-z-]+\))['\"]?[;,]?" + SP + r"*$")

paths = []
for dirpath, _, filenames in os.walk(root):
    for fn in filenames:
        if fn.endswith((".css", ".ts", ".tsx")):
            full = os.path.join(dirpath, fn)
            if os.path.islink(full) or not os.path.isfile(full):
                continue
            rel = os.path.relpath(full, root).replace(os.sep, "/")
            if rel != "tokens.css":
                paths.append(rel)
paths.sort(key=os.fsencode)

for rel in paths:
    with open(os.path.join(root, rel), "r", encoding="utf-8", errors="surrogateescape", newline="") as fh:
        # Match grep's line model: split on LF only (preserving CR on CRLF and lone-CR lines for SP matching).
        lines = fh.read().split("\n")
    hex_n = col_n = fs_n = fsem_n = fsrem_n = rad_n = sh_n = 0
    for line in lines:
        if not HEX_SKIP.search(line):
            hex_n += len(HEX.findall(line))
        col_n += len(COL.findall(line))
        for unit in FS.findall(line):
            if unit in ("", "px"):
                fs_n += 1
            elif unit == "em":
                fsem_n += 1
            elif unit == "rem":
                fsrem_n += 1
        rad_n += len(RAD.findall(line))
        if SH_LINE.search(line) and not SH_OK.search(line):
            sh_n += 1
    for k, n in (("hex", hex_n), ("col", col_n), ("fs", fs_n), ("fsem", fsem_n), ("fsrem", fsrem_n), ("rad", rad_n), ("sh", sh_n)):
        if n > 0:
            print(f"{k} {rel} {n}")
PY
