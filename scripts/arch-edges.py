#!/usr/bin/env python3
"""Layer-boundary and back-edge ratchet for crates/nunchiro-core/src/.

Reads architecture/layers.toml and scans production Rust source under crates/nunchiro-core/src/
(stripping comments, strings, char literals, and #[cfg(test)] items/files). Enforces:
  1. Every non-test top-level module in crates/nunchiro-core/src/lib.rs is assigned once in layers.toml.
  2. Directed back edges (from rank < to rank) match architecture/back-edges.baseline:
     no new pair may appear, and refs per pair may only fall.
  3. Production `use super::*` count may only fall.

Usage:
  python3 -B scripts/arch-edges.py [--check] [--layers FILE] [--baseline FILE] [ROOT]
  python3 -B scripts/arch-edges.py --dump [--layers FILE] [ROOT]
  python3 -B scripts/arch-edges.py --self-test
"""
import argparse
import re
import sys
import tempfile
import tomllib
from collections import defaultdict
from pathlib import Path

RAW_STR = re.compile(r'b?r(#*)"')
CHAR_LIT = re.compile(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'")
CFG_TEST = re.compile(r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]")
MOD_DECL = re.compile(r"(?:^|\n)\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_]\w*)\s*;")
USE_PATH = re.compile(r"\buse\s+((?:crate|super)\s*::[^;]+);")
CRATE_REF = re.compile(r"\bcrate::([A-Za-z_]\w*)\b")
SUPER_REF = re.compile(r"(?<!::)\b((?:super\s*::\s*)+)([A-Za-z_]\w*)\b")
SUPER_STAR = re.compile(r"\buse\s+super::\*")


def blank_non_code(src: str) -> str:
    """Replace comments, string literals, and char literals with spaces while preserving newlines."""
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
        elif c in "br" and (m := RAW_STR.match(src, i)) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            close = '"' + m.group(1)
            j = src.find(close, m.end())
            j = n if j < 0 else j + len(close)
            out.append(re.sub(r"[^\n]", " ", src[i:j]))
            i = j
        elif c == '"' or (c == "b" and src.startswith('b"', i) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))):
            j = i + (2 if c == "b" else 1)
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


def cfg_test_spans(clean: str) -> list[tuple[int, int]]:
    """Return non-overlapping (start, end) character spans of #[cfg(test)]-gated items in blanked code."""
    spans: list[tuple[int, int]] = []
    n = len(clean)
    for m in CFG_TEST.finditer(clean):
        idx = m.start()
        if any(a <= idx <= b for a, b in spans):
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
            if clean[q] == "{":
                end = find_close_brace(clean, q)
            elif clean[q] == "}":
                end = q - 1  # last field/variant with no trailing comma; keep enclosing `}`
            else:
                end = q  # `;` or `,`
            spans.append((idx, end))
    return spans


def strip_cfg_test(src: str) -> str:
    """Return code with comments, strings, char literals, and #[cfg(test)] items blanked."""
    clean = blank_non_code(src)
    spans = cfg_test_spans(clean)
    if not spans:
        return clean
    out = list(clean)
    for a, b in spans:
        for k in range(a, b + 1):
            if out[k] != "\n":
                out[k] = " "
    return "".join(out)


def load_layers(path: Path) -> tuple[dict[str, tuple[str, int]], list[str]]:
    """Return (mod -> (layer_id, rank), errors) from layers.toml."""
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    layers = data.get("layers", {})
    mod_layer: dict[str, tuple[str, int]] = {}
    errors: list[str] = []
    for layer_id, cfg in sorted(layers.items()):
        rank = int(cfg["rank"])
        for mod in cfg.get("modules", []):
            if mod in mod_layer:
                prev_id, _ = mod_layer[mod]
                errors.append(f"layers.toml: module `{mod}` listed in both {prev_id} and {layer_id}")
            else:
                mod_layer[mod] = (layer_id, rank)
    return mod_layer, errors


def declared_prod_modules(core_src: Path) -> list[str]:
    """Return sorted non-test top-level `mod <name>;` declarations in lib.rs."""
    lib_rs = core_src / "lib.rs"
    if not lib_rs.is_file():
        return []
    prod = strip_cfg_test(lib_rs.read_text(encoding="utf-8", errors="replace"))
    return sorted(set(MOD_DECL.findall(prod)))


def is_test_file(rel: Path) -> bool:
    name = rel.name
    if name == "tests.rs" or name.endswith("_tests.rs") or name.startswith("tests_"):
        return True
    return "tests" in rel.parts


def module_depth(rel: Path) -> int:
    """Return module nesting depth relative to crates/nunchiro-core/src/ (lib.rs = 0, foo.rs / foo/mod.rs = 1, etc.)."""
    if rel == Path("lib.rs"):
        return 0
    if rel.name == "mod.rs":
        return len(rel.parts) - 1
    return len(rel.parts)


def _split_use_group(body: str) -> list[str]:
    """Split top-level comma-separated items inside `{...}`."""
    items: list[str] = []
    buf: list[str] = []
    depth = 0
    for ch in body:
        if ch == "{":
            if depth > 0:
                buf.append(ch)
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                break
            buf.append(ch)
        elif ch == "," and depth == 1:
            items.append("".join(buf).strip())
            buf = []
        elif depth >= 1:
            buf.append(ch)
    if buf:
        items.append("".join(buf).strip())
    return [it for it in items if it]


def _collect_use_refs(expr: str, cur_depth: int, known_mods: set[str], refs: list[str]) -> None:
    s = expr.strip()
    if not s:
        return
    if s.startswith("{"):
        for item in _split_use_group(s):
            _collect_use_refs(item, cur_depth, known_mods, refs)
        return
    if m := re.match(r"^crate\s*::\s*(.*)$", s, re.S):
        _collect_use_refs(m.group(1), 0, known_mods, refs)
        return
    if m := re.match(r"^super\s*::\s*(.*)$", s, re.S):
        if cur_depth > 0:
            _collect_use_refs(m.group(1), cur_depth - 1, known_mods, refs)
        return
    if m := re.match(r"^self\s*::\s*(.*)$", s, re.S):
        _collect_use_refs(m.group(1), cur_depth, known_mods, refs)
        return
    if cur_depth == 0:
        im = re.match(r"^([A-Za-z_]\w*)", s)
        if im and im.group(1) in known_mods:
            refs.append(im.group(1))


def extract_crate_refs(prod_code: str, known_mods: set[str], depth: int = 1) -> list[str]:
    """Extract referenced top-level module names from production code (both crate:: and root-reaching super::)."""
    refs: list[str] = []
    use_spans: list[tuple[int, int]] = []
    for m in USE_PATH.finditer(prod_code):
        use_spans.append((m.start(), m.end()))
        _collect_use_refs(m.group(1), depth, known_mods, refs)
    if use_spans:
        chars = list(prod_code)
        for a, b in use_spans:
            for k in range(a, b):
                if chars[k] != "\n":
                    chars[k] = " "
        rest = "".join(chars)
    else:
        rest = prod_code
    for m in CRATE_REF.finditer(rest):
        if m.group(1) in known_mods:
            refs.append(m.group(1))
    if depth > 0:
        for m in SUPER_REF.finditer(rest):
            hops = len(re.findall(r"\bsuper\b", m.group(1)))
            if hops == depth and m.group(2) in known_mods:
                refs.append(m.group(2))
    return refs


def scan_core(root: Path, layers_path: Path) -> tuple[dict[tuple[str, str], int], int, list[str], dict[str, tuple[str, int]]]:
    """Scan crates/nunchiro-core/src and return (back_edges, super_star_count, errors, mod_layer)."""
    core_src = root / "crates/nunchiro-core/src"
    mod_layer, errors = load_layers(layers_path)
    prod_mods = declared_prod_modules(core_src)
    known = set(prod_mods)

    for mod in prod_mods:
        if mod not in mod_layer:
            errors.append(
                f"unassigned module `{mod}` in crates/nunchiro-core/src/lib.rs: "
                f"assign it to a layer in architecture/layers.toml"
            )
    for mod in sorted(mod_layer):
        if prod_mods and mod not in known:
            errors.append(
                f"stale module `{mod}` in architecture/layers.toml: "
                f"no non-test `mod {mod};` in crates/nunchiro-core/src/lib.rs"
            )

    back_edges: dict[tuple[str, str], int] = defaultdict(int)
    super_star = 0
    if not core_src.is_dir():
        return dict(back_edges), super_star, errors, mod_layer

    for p in sorted(core_src.rglob("*.rs")):
        rel = p.relative_to(core_src)
        if rel == Path("lib.rs") or is_test_file(rel):
            continue
        src_mod = rel.parts[0].removesuffix(".rs")
        if src_mod not in mod_layer:
            continue
        prod = strip_cfg_test(p.read_text(encoding="utf-8", errors="replace"))
        super_star += len(SUPER_STAR.findall(prod))
        _, src_rank = mod_layer[src_mod]
        for target in extract_crate_refs(prod, known, depth=module_depth(rel)):
            if target == src_mod or target not in mod_layer:
                continue
            _, dst_rank = mod_layer[target]
            if src_rank < dst_rank:
                back_edges[(src_mod, target)] += 1
    return dict(back_edges), super_star, errors, mod_layer


def parse_baseline(text: str) -> tuple[int, dict[tuple[str, str], int]]:
    """Parse back-edges.baseline -> (super_star_cap, {(from, to): refs})."""
    super_star = 0
    pairs: dict[tuple[str, str], int] = {}
    for raw in text.splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) == 2 and parts[0] == "super_star":
            super_star = int(parts[1])
        elif len(parts) == 3:
            pairs[(parts[0], parts[1])] = int(parts[2])
        else:
            raise ValueError(f"invalid back-edges.baseline line: {raw!r}")
    return super_star, pairs


def format_baseline(super_star: int, back_edges: dict[tuple[str, str], int]) -> str:
    lines = [
        "# Per-pair directed back-edges in crates/nunchiro-core/src/ against architecture/layers.toml.",
        "# Format: `super_star <count>` followed by sorted `<from> <to> <refs>` lines.",
        "# Rule: no new back-edge pair may be added; refs per pair and super_star may only fall.",
        f"super_star {super_star}",
    ]
    for (src, dst), refs in sorted(back_edges.items()):
        lines.append(f"{src} {dst} {refs}")
    return "\n".join(lines) + "\n"


def evaluate(
    back_edges: dict[tuple[str, str], int],
    super_star: int,
    mod_layer: dict[str, tuple[str, int]],
    base_super: int,
    base_pairs: dict[tuple[str, str], int],
    head_super: int | None = None,
    head_pairs: dict[tuple[str, str], int] | None = None,
) -> list[str]:
    """Compare measured counts against allowed baseline (and optional head baseline against base)."""
    bad: list[str] = []
    if super_star > base_super:
        bad.append(
            f"production `use super::*` count rose to {super_star} (allowed {base_super}): "
            f"import named items instead of glob-importing `super::*`"
        )
    for (src, dst), refs in sorted(back_edges.items()):
        allowed = base_pairs.get((src, dst), 0)
        if refs > allowed:
            sl = mod_layer.get(src, ("?", 0))[0]
            dl = mod_layer.get(dst, ("?", 0))[0]
            if allowed == 0:
                bad.append(
                    f"forbidden new back edge `{src}` ({sl}) -> `{dst}` ({dl}) ({refs} refs, allowed 0): "
                    f"pass facts down or return effects up instead of importing a higher layer"
                )
            else:
                bad.append(
                    f"back edge `{src}` ({sl}) -> `{dst}` ({dl}) grew to {refs} refs (allowed {allowed}): "
                    f"do not add new references across an upward layer boundary"
                )
    if head_super is not None and head_super > base_super:
        bad.append(
            f"architecture/back-edges.baseline raised super_star to {head_super} (allowed {base_super})"
        )
    if head_pairs is not None:
        for pair, refs in sorted(head_pairs.items()):
            allowed = base_pairs.get(pair, 0)
            if refs > allowed:
                bad.append(
                    f"architecture/back-edges.baseline raised `{pair[0]} -> {pair[1]}` to {refs} (allowed {allowed})"
                )
    active_super = head_super if head_super is not None else base_super
    if super_star < active_super:
        bad.append(
            f"tighten architecture/back-edges.baseline: super_star shrank to {super_star} (baseline {active_super}); "
            f"run: python3 -B scripts/arch-edges.py --dump > architecture/back-edges.baseline"
        )
    active_pairs = head_pairs if head_pairs is not None else base_pairs
    for (src, dst), cap in sorted(active_pairs.items()):
        cur = back_edges.get((src, dst), 0)
        if cur < cap:
            bad.append(
                f"tighten architecture/back-edges.baseline: `{src} -> {dst}` shrank to {cur} refs (baseline {cap}); "
                f"run: python3 -B scripts/arch-edges.py --dump > architecture/back-edges.baseline"
            )
    return bad


def self_test() -> None:
    layers_toml = (
        '[layers.L1]\nname = "platform"\nrank = 1\nmodules = ["store"]\n'
        '[layers.L2]\nname = "domains"\nrank = 2\nmodules = ["ledger"]\n'
        '[layers.L3]\nname = "registry"\nrank = 3\nmodules = ["sessions"]\n'
    )
    with tempfile.TemporaryDirectory(prefix="arch-edges-test-") as tmp:
        root = Path(tmp)
        core = root / "crates/nunchiro-core/src"
        arch = root / "architecture"
        core.mkdir(parents=True)
        arch.mkdir(parents=True)
        (arch / "layers.toml").write_text(layers_toml)
        (core / "lib.rs").write_text("mod store;\nmod ledger;\nmod sessions;\n#[cfg(test)]\nmod only_tests;\n")
        (core / "store.rs").write_text("pub fn save() {}\n")
        (core / "ledger.rs").write_text(
            'use crate::store::save;\n'
            '// crate::sessions::nope();\n'
            'const DOC: &str = "use crate::sessions::nope; use super::*;";\n'
            '#[cfg(test)]\nmod tests {\n    use super::*;\n    use crate::sessions::State;\n}\n'
        )
        (core / "sessions.rs").write_text("use crate::{ledger, store};\npub struct State;\n")
        baseline = format_baseline(0, {})
        (arch / "back-edges.baseline").write_text(baseline)

        # 1. Clean layered graph passes (downward edges, comments/strings, #[cfg(test)] ignored)
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        assert errs == [], errs
        assert edges == {} and ss == 0, (edges, ss)
        base_ss, base_pairs = parse_baseline(baseline)
        assert evaluate(edges, ss, ml, base_ss, base_pairs) == []

        # 2. Forbidden new back edge (L2 -> L3) fails
        (core / "ledger.rs").write_text("use crate::sessions::State;\n")
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        bad = evaluate(edges, ss, ml, base_ss, base_pairs)
        assert len(bad) == 1 and "forbidden new back edge `ledger` (L2) -> `sessions` (L3)" in bad[0], bad

        # 3. Baselined pair: staying flat passes; shrinking without tightening fails; shrinking + tightening passes; growing fails
        base_with_pair = parse_baseline(format_baseline(0, {("ledger", "sessions"): 2}))
        assert evaluate({("ledger", "sessions"): 2}, 0, ml, *base_with_pair) == []
        stale = evaluate({("ledger", "sessions"): 1}, 0, ml, *base_with_pair)
        assert len(stale) == 1 and "tighten architecture/back-edges.baseline" in stale[0] and "--dump" in stale[0], stale
        assert evaluate({("ledger", "sessions"): 1}, 0, ml, *base_with_pair, head_super=0, head_pairs={("ledger", "sessions"): 1}) == []
        grew = evaluate({("ledger", "sessions"): 3}, 0, ml, *base_with_pair)
        assert len(grew) == 1 and "grew to 3 refs (allowed 2)" in grew[0], grew

        # 4. super:: resolution by module depth
        assert module_depth(Path("lib.rs")) == 0
        assert module_depth(Path("store.rs")) == 1
        assert module_depth(Path("store/mod.rs")) == 1
        assert module_depth(Path("store/sub.rs")) == 2
        assert module_depth(Path("store/sub/mod.rs")) == 2
        assert module_depth(Path("store/sub/leaf.rs")) == 3

        # Accept: intra-module `super::helper` at depth 2 stays within `store` (not a crate-root edge)
        (core / "ledger.rs").write_text("use crate::store::save;\n")
        (core / "store.rs").unlink()
        (core / "store").mkdir()
        (core / "store/mod.rs").write_text("pub fn save() {}\nmod sub;\n")
        (core / "store/sub.rs").write_text("use super::save;\nfn f() { super::save(); }\n")
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        assert errs == [] and edges == {} and ss == 0, (errs, edges, ss)

        # Reject: depth-1 `use super::sessions::State;` and grouped `use super::{sessions::State};`
        (core / "store/mod.rs").write_text("use super::sessions::State;\nuse super::{sessions::State as S2};\npub fn save() {}\nmod sub;\n")
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        assert edges == {("store", "sessions"): 2}, edges
        bad = evaluate(edges, ss, ml, base_ss, base_pairs)
        assert len(bad) == 1 and "forbidden new back edge `store` (L1) -> `sessions` (L3)" in bad[0], bad

        # Reject: depth-2 `use super::super::sessions::State;` and inline `super::sessions::Foo` at depth 1
        (core / "store/mod.rs").write_text("pub fn save() { let _ = super::sessions::State; }\nmod sub;\n")
        (core / "store/sub.rs").write_text("use super::super::sessions::State;\nfn g() { let _ = super::super::sessions::State; }\n")
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        assert edges == {("store", "sessions"): 3}, edges
        bad = evaluate(edges, ss, ml, base_ss, base_pairs)
        assert len(bad) == 1 and "(3 refs, allowed 0)" in bad[0], bad
        (core / "store/mod.rs").write_text("pub fn save() {}\nmod sub;\n")
        (core / "store/sub.rs").write_text("use super::save;\n")

        # 5. New production `use super::*` fails (not misclassified as a module edge)
        (core / "ledger.rs").write_text("mod inner { use super::*; }\n")
        edges, ss, errs, ml = scan_core(root, arch / "layers.toml")
        assert edges == {} and ss == 1, (edges, ss)
        bad = evaluate(edges, ss, ml, base_ss, base_pairs)
        assert len(bad) == 1 and "use super::*" in bad[0], bad

        # 6. Unassigned module in lib.rs fails
        (core / "lib.rs").write_text("mod store;\nmod ledger;\nmod sessions;\nmod rogue;\n")
        _, _, errs, _ = scan_core(root, arch / "layers.toml")
        assert any("unassigned module `rogue`" in e for e in errs), errs


def main() -> int:
    ap = argparse.ArgumentParser(description="Check or dump crates/nunchiro-core layer back edges.")
    ap.add_argument("--self-test", action="store_true", help="Run built-in accept/reject fixtures")
    ap.add_argument("--dump", action="store_true", help="Print current baseline format to stdout")
    ap.add_argument("--check", action="store_true", help="Check against baseline (default)")
    ap.add_argument("--layers", type=Path, default=None, help="Path to layers.toml")
    ap.add_argument("--baseline", type=Path, default=None, help="Path to back-edges.baseline")
    ap.add_argument("root", nargs="?", type=Path, default=Path("."), help="Repository root")
    args = ap.parse_args()

    if args.self_test:
        self_test()
        print("arch-edges: self-test ok")
        return 0

    root = args.root
    layers_path = args.layers or (root / "architecture/layers.toml")
    baseline_path = args.baseline or (root / "architecture/back-edges.baseline")
    if not layers_path.is_file():
        print(f"arch-edges: missing {layers_path}", file=sys.stderr)
        return 2

    edges, super_star, errs, mod_layer = scan_core(root, layers_path)
    if args.dump:
        if errs:
            for e in errs:
                print(f"arch-edges: {e}", file=sys.stderr)
            return 1
        sys.stdout.write(format_baseline(super_star, edges))
        return 0

    if not baseline_path.is_file():
        print(f"arch-edges: missing {baseline_path}", file=sys.stderr)
        return 2
    base_ss, base_pairs = parse_baseline(baseline_path.read_text(encoding="utf-8"))
    bad = errs + evaluate(edges, super_star, mod_layer, base_ss, base_pairs)
    if bad:
        for b in bad:
            print(f"arch-edges: {b}", file=sys.stderr)
        return 1
    print(f"arch-edges: ok ({len(edges)} back-edge pairs, {sum(edges.values())} refs, {super_star} use super::*)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
