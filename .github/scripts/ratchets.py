#!/usr/bin/env python3
"""CI lint stage: the ratchets of scripts/ against a base commit (a pull request's base, or the commit before a main
tip). Run from the repository root:  python3 -B .github/scripts/ratchets.py BASE_REF
CI runs the base commit's copy of this file, and everything it judges by comes from the base commit too (the
baselines, the raw-literal counter scripts/raw-literals.sh and the scorecard's source-file pattern), so a change cannot
loosen its own gate; only the counted files come from the checkout.

1. No baseline gains a line or a higher count: scripts/dead-click.baseline, scripts/noop-click.baseline and
   scripts/overlap.baseline only lose lines (the browser scans that read them run in the web job's core set; the no-op
   scan runs in the weekly full run, full.yml); a number in scripts/raw-literals.baseline or scripts/file-sizes.baseline
   may rise only as far as the base commit's own count, which the gate allows anyway (catching the file up with main).
2. No raw-literal count (scripts/raw-literal-ratchet.sh) and no source file's line count (scripts/file-size-ratchet.sh)
   rises above the larger of its base baseline number and the base commit's own count: main may already be over a
   baseline (that is its own fix), but no change makes it worse.
Exit 0 pass, 1 a ratchet failed, 2 usage or no such base commit.
3. No Rust function in source (scripts/fn-sizes.py, clippy::too_many_lines' 100 code lines) passes 100 code
   lines, or its scripts/fn-sizes.baseline number, or the base commit's own count.
"""
import importlib.util, io, subprocess, sys, tarfile, tempfile
from pathlib import Path

SETS = ("scripts/dead-click.baseline", "scripts/noop-click.baseline", "scripts/overlap.baseline")
RAW, SIZES = "scripts/raw-literals.baseline", "scripts/file-sizes.baseline"
FNS, FN_LIMIT = "scripts/fn-sizes.baseline", 100  # scripts/fn-sizes.py
LIMIT = 2000  # scripts/file-size-ratchet.sh


def lines(text):
    return [l for l in text.splitlines() if l.strip() and not l.startswith("#")]


def raw_counts(text):  # "kind path count"
    return {tuple(l.split()[:2]): int(l.split()[2]) for l in lines(text)}


def size_counts(text):  # "count path"
    return {l.split(None, 1)[1].strip(): int(l.split(None, 1)[0]) for l in lines(text)}


def read(path):
    return Path(path).read_text() if Path(path).is_file() else ""


def main():
    if len(sys.argv) != 2:
        print(__doc__.split("\n\n")[0], file=sys.stderr)
        return 2
    ref, bad = sys.argv[1], []
    if subprocess.run(["git", "rev-parse", "--verify", "--quiet", ref + "^{commit}"], capture_output=True).returncode:
        print(f"ratchets: no base commit {ref} (fetch it: the checkout needs fetch-depth 0)", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        with tarfile.open(fileobj=io.BytesIO(subprocess.run(["git", "archive", ref], capture_output=True, check=True).stdout)) as t:
            t.extractall(base, filter="data")
        for path in SETS:
            bad += [f"{path} gained a line: {l}" for l in sorted(set(lines(read(path))) - set(lines(read(base / path))))]
        # raw literals: the base's counter over both trees
        count = lambda src: raw_counts(subprocess.run(["sh", str(base / "scripts/raw-literals.sh"), str(src)],  # noqa: E731
                                                      capture_output=True, text=True, check=True).stdout)
        allowed = raw_counts(read(base / RAW))
        for k, n in count(base / "web/src").items():
            allowed[k] = max(allowed.get(k, 0), n)
        bad += [f"raw literals: {a} {p}: {n}, allowed {allowed.get((a, p), 0)}" for (a, p), n in sorted(count(Path("web/src")).items())
                if n > allowed.get((a, p), 0)]
        # the baseline may catch up with what the gate already allows, never pass it
        bad += [f"{RAW} raised {k}: to {n}, allowed {allowed.get(k, 0)}" for k, n in sorted(raw_counts(read(RAW)).items())
                if n > allowed.get(k, 0)]

        # file sizes: the base's source-file pattern (scorecard.py SOURCE, NOT_SOURCE), as the judge counts
        spec = importlib.util.spec_from_file_location("base_scorecard", base / "scripts/measure/scorecard.py")
        card = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(card)
        source = lambda p: card.SOURCE.search(p) and not card.NOT_SOURCE.search(p)  # noqa: E731
        size = lambda f: f.read_bytes().count(b"\n") if f.is_file() else 0  # noqa: E731
        listed = size_counts(read(base / SIZES))
        for p in subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.splitlines():
            if source(p):
                cap = max(listed.get(p, LIMIT), size(base / p))
                if size(Path(p)) > cap:
                    bad.append(f"file size: {p}: {size(Path(p))} lines, allowed {cap}")
        bad += [f"{SIZES} raised {p}: to {n}, allowed {max(listed.get(p, 0), size(base / p))}"
                for p, n in sorted(size_counts(read(SIZES)).items()) if n > max(listed.get(p, 0), size(base / p))]
        # function sizes: the base's counter over both trees (no build; clippy's too_many_lines bar)
        if (base / "scripts/fn-sizes.py").is_file():
            def fns(root):
                run = subprocess.run([sys.executable, "-I", str(base / "scripts/fn-sizes.py"), str(root)],
                                     capture_output=True, text=True)
                if run.returncode:  # fail closed, with the counter's own words
                    bad.append(f"fn-sizes.py failed on {root}: {run.stderr.strip()[-400:]}")
                    return None
                return {l.split()[1]: int(l.split()[0]) for l in run.stdout.splitlines()}
            listed_fns, base_fns, head_fns = ({k: int(n) for n, k in (l.split() for l in lines(read(base / FNS)))},
                                              fns(base) or {}, fns(Path(".")) or {})
            for k, n in sorted(head_fns.items()):
                cap = max(listed_fns.get(k, FN_LIMIT), base_fns.get(k, 0))
                if n > cap:
                    bad.append(f"function size: {k}: {n} code lines, allowed {cap}")
            bad += [f"{FNS} raised {k}: to {n}, allowed {max(listed_fns.get(k, 0), base_fns.get(k, 0))}"
                    for n, k in ((int(a), b) for a, b in (l.split() for l in lines(read(FNS))))
                    if n > max(listed_fns.get(k, 0), base_fns.get(k, 0))]
    for b in bad:
        print(f"ratchets: {b}", file=sys.stderr)
    if bad:
        print("ratchets failed: a baseline may only shrink, and no count may rise above its baseline or main's own "
              "(use a token from web/src/tokens.css; split a long file or move its tests to a sibling tests.rs; split a long function)", file=sys.stderr)
        return 1
    print("ratchets: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
