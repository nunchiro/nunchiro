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
   lines, or its scripts/fn-sizes.baseline number, or the base commit's own count. A function moved to another file
   keeps its cap: an unlisted long function is accepted when the base had a function of the same name over the limit
   at another path that is gone there in the head, at most that entry's cap; each base entry is claimed once. The
   baseline's entry may move with it in the same change (renamed to the new path, the old one gone).
4. The total of hand-written deadlines in Rust tests (scripts/test-deadlines.py: `Instant::now() + ...`) does not rise
   above the larger of scripts/test-deadlines.baseline and the base commit's own total. New waits use the shared
   `wait_until`/`wait_for` in crates/nunchiro-core/tests/fixtures/home.rs.
5. CHANGELOG.md changes only in a fold (scripts/changelog-fold.py): a changelog.d/ fragment deleted or a version file
   changed, and nothing else changed outside the version files and changelog.d/. Every other change adds its line as
   changelog.d/<slug>.md, so open pull requests no longer conflict on the same lines under "## Next". changelog.d/ holds
   only README.md, .gitkeep and top-level lowercase <slug>.md files: the fold skips any other name.
Not a failure: a "near limit" line for each source file the change touches (git diff against BASE_REF) within
40 lines of its cap, and each function in such a file within 5 lines of the 100-line limit, so a change
sees the ratchet before main moves under it.
Self-test (no repository needed): python3 -B .github/scripts/ratchets.py --self-test
"""
import importlib.util, io, re, subprocess, sys, tarfile, tempfile
from pathlib import Path

SETS = ("scripts/dead-click.baseline", "scripts/noop-click.baseline", "scripts/overlap.baseline")
RAW, SIZES = "scripts/raw-literals.baseline", "scripts/file-sizes.baseline"
FNS, FN_LIMIT = "scripts/fn-sizes.baseline", 100  # scripts/fn-sizes.py
DEADLINES = "scripts/test-deadlines.baseline"  # scripts/test-deadlines.py
LIMIT = 2000  # scripts/file-size-ratchet.sh
NEAR_FILE, NEAR_FN = 40, 5  # headroom that earns a "near limit" line
# what a version pull request changes besides CHANGELOG.md and the folded fragments (as Version 0.1.1 did)
VERSION_FILES = {"Cargo.toml", "Cargo.lock", "app/src-tauri/Cargo.toml", "app/src-tauri/Cargo.lock",
                 "app/src-tauri/tauri.conf.json"}


def changelog_verdict(changes):
    """Rule 5 over `git diff -z --name-status --no-renames` rows (status, path). Returns the failures."""
    # the fold reads changelog.d/*.md only, so any other name there (note.txt, UP.MD, sub/s.md, a non-ASCII name) is a
    # line that never ships
    bad = [f"{p}: a file in changelog.d/ is README.md, .gitkeep or a fragment <short-slug>.md (lowercase a-z, 0-9, "
           "hyphens)" for s, p in changes if s != "D" and p.startswith("changelog.d/")
           and not re.fullmatch(r"changelog\.d/(README\.md|\.gitkeep|[a-z0-9][a-z0-9-]*\.md)", p)]
    paths = {p for _, p in changes}
    if "CHANGELOG.md" not in paths:
        return bad
    folded = any(s == "D" and p.startswith("changelog.d/") and p.endswith(".md") and p != "changelog.d/README.md"
                 for s, p in changes)
    # a version bump with no fragment left (its lines already under "## Next") only renames the heading
    if (folded or paths & VERSION_FILES) and not {p for p in paths - VERSION_FILES - {"CHANGELOG.md"}
                                                  if not p.startswith("changelog.d/")}:
        return bad
    return bad + ["CHANGELOG.md is edited: add your line as a new file changelog.d/<short-slug>.md instead (see "
                  "changelog.d/README.md); only the version bump folds them in (scripts/changelog-fold.py --version "
                  "X.Y.Z)"]


def lines(text):
    return [l for l in text.splitlines() if l.strip() and not l.startswith("#")]


def raw_counts(text):  # "kind path count"
    return {tuple(l.split()[:2]): int(l.split()[2]) for l in lines(text)}


def size_counts(text):  # "count path"
    return {l.split(None, 1)[1].strip(): int(l.split(None, 1)[0]) for l in lines(text)}


def fn_verdicts(listed, base_fns, head_fns, listed_head, head_all=None):
    """Rule 3 over plain maps (`path::name` -> code lines): `listed` and `base_fns` are the base's baseline and counts,
    `head_fns` and `listed_head` the head's. Returns the failures. A head key over its cap that is new at its path may
    claim one base entry of the same name over the limit whose path is gone in the head (`moved`), at most that
    entry's cap; the head baseline may list the claimed key in place of the old one, never above that cap. `head_all`
    is every head function with its count (`fn-sizes.py --all`): an entry is gone only when no function of its name is
    left at its path at all, so trimming one below the limit frees nothing for a copy. Without it (a base whose counter
    lists only the long ones) the long ones stand in."""
    cap_of = lambda k: max(listed.get(k, 0), base_fns.get(k, 0))  # noqa: E731
    present = head_all if head_all is not None else head_fns
    gone = sorted(k for k in set(listed) | set(base_fns)
                  if k not in present and max(listed.get(k, 0), base_fns.get(k, 0)) > FN_LIMIT)
    claims, bad = {}, []

    def claim(k, n):
        name = k.rsplit("::", 1)[-1]
        free = [e for e in gone if e.rsplit("::", 1)[-1] == name and e not in claims.values()
                and e.rsplit("::", 1)[0] != k.rsplit("::", 1)[0]]
        fits = [e for e in free if n <= cap_of(e)]
        if fits:
            claims[k] = fits[0]
        return claims.get(k)

    for k, n in sorted(head_fns.items()):
        cap = max(listed.get(k, FN_LIMIT), base_fns.get(k, 0))
        new = k not in listed and k not in base_fns
        if n > cap and not (new and claim(k, n)):
            bad.append(f"function size: {k}: {n} code lines, allowed {cap}")
    for k, n in sorted(listed_head.items()):
        allowed = max(listed.get(k, 0), base_fns.get(k, 0))
        moved = claims.get(k) if k not in listed and k not in base_fns else None
        if moved and moved not in listed_head:  # the entry moved with its function: the old key is gone
            allowed = max(allowed, cap_of(moved))
        if n > allowed:
            bad.append(f"{FNS} raised {k}: to {n}, allowed {allowed}")
    return bad


def near_limit(touched, files, fns):
    """The non-failing headroom lines: `files` maps path -> (lines, cap), `fns` maps `path::name` -> code lines; only
    paths in `touched` count, and only ones still within their cap (over it is a failure, reported elsewhere)."""
    out = [f"near limit: {p}: {n} lines, cap {cap}" for p, (n, cap) in sorted(files.items())
           if p in touched and cap - NEAR_FILE <= n <= cap]
    out += [f"near limit: function {k}: {n} code lines, limit {FN_LIMIT}" for k, n in sorted(fns.items())
            if k.rsplit("::", 1)[0] in touched and FN_LIMIT - NEAR_FN <= n <= FN_LIMIT]
    return out


def self_test():
    near = near_limit({"a.rs", "b.rs"}, {"a.rs": (1960, 2000), "b.rs": (1959, 2000), "c.rs": (1999, 2000), "d.rs": (2001, 2000)},
                      {"a.rs::f": 95, "a.rs::g": 94, "a.rs::h": 101, "c.rs::f": 100})
    assert near == ["near limit: a.rs: 1960 lines, cap 2000", "near limit: function a.rs::f: 95 code lines, limit 100"], near
    base = {"big.rs::serve": 300, "big.rs::other": 150}
    listed = dict(base)
    # moved, same size, baseline entry moved too: passes
    head = {"small.rs::serve": 300, "big.rs::other": 150}
    assert fn_verdicts(listed, base, head, {"small.rs::serve": 300, "big.rs::other": 150}) == [], "moved same size"
    # moved, and smaller, the baseline not yet renamed (old key kept): the function passes; the stale line is no rise
    assert fn_verdicts(listed, base, {"small.rs::serve": 290, "big.rs::other": 150}, listed) == []
    # moved and grown: fails
    assert fn_verdicts(listed, base, {"small.rs::serve": 301, "big.rs::other": 150}, listed), "moved and grown"
    # two copies of one moved function: the second fails
    two = fn_verdicts(listed, base, {"a.rs::serve": 300, "b.rs::serve": 300, "big.rs::other": 150}, listed)
    assert len(two) == 1 and "b.rs::serve" in two[0], two
    # a new function with an unrelated name: fails, even with a free base entry
    assert fn_verdicts(listed, base, {"small.rs::fresh": 120, "big.rs::other": 150}, listed), "unrelated name"
    # a function still at its path does not free its entry for a copy elsewhere
    assert fn_verdicts(listed, base, {"big.rs::serve": 300, "x.rs::serve": 200, "big.rs::other": 150}, listed)
    # the baseline cannot list the new key above the moved cap, nor list a key nothing claimed
    assert fn_verdicts(listed, base, head, {"small.rs::serve": 301, "big.rs::other": 150}), "renamed entry raised"
    assert fn_verdicts(listed, base, {"big.rs::serve": 300, "big.rs::other": 150},
                       {"big.rs::serve": 300, "big.rs::other": 150, "c.rs::serve": 300}), "unclaimed entry"
    # trim and copy: the old one shrank under the limit but is still there, so its cap is not free for a copy
    trimmed = {"x.rs::serve": 300, "big.rs::other": 150}
    assert fn_verdicts(listed, base, trimmed, listed, {**trimmed, "big.rs::serve": 95}), "trim and copy"
    # with every head function known, a real move (none left at the old path) still passes
    assert fn_verdicts(listed, base, head, {"small.rs::serve": 300, "big.rs::other": 150}, dict(head)) == []
    # the unchanged rules: a listed function may not grow; an unlisted one may not pass the limit
    assert fn_verdicts(listed, base, {"big.rs::serve": 301, "big.rs::other": 150}, listed)
    assert fn_verdicts(listed, base, {"big.rs::serve": 300, "big.rs::other": 150, "n.rs::f": 101}, listed)
    assert fn_verdicts(listed, base, {"big.rs::serve": 300, "big.rs::other": 150}, listed) == []
    # rule 5: CHANGELOG.md alone fails; a fragment passes; a fold (fragments gone, version files) passes
    assert changelog_verdict([("M", "CHANGELOG.md")]), "changelog edited"
    assert changelog_verdict([("A", "changelog.d/x.md"), ("M", "src/a.rs")]) == []
    fold = [("M", "CHANGELOG.md"), ("D", "changelog.d/x.md"), ("M", "Cargo.toml"), ("M", "app/src-tauri/tauri.conf.json")]
    assert changelog_verdict(fold) == []
    assert changelog_verdict(fold + [("M", "src/a.rs")]), "a fold with code"
    assert changelog_verdict([("M", "CHANGELOG.md"), ("D", "changelog.d/README.md")]), "the README is no fragment"
    assert changelog_verdict([("M", "CHANGELOG.md"), ("M", "Cargo.toml"), ("M", "Cargo.lock")]) == [], "a bump, no fragment"
    assert changelog_verdict([("M", "CHANGELOG.md"), ("A", "changelog.d/x.md")]), "a fragment does not make a fold"
    for name in ("note.txt", "UP.MD", "sub/s.md", "été.md"):
        assert changelog_verdict([("A", f"changelog.d/{name}")]), name
    assert changelog_verdict([("A", "changelog.d/.gitkeep"), ("D", "changelog.d/note.txt")]) == []


def read(path):
    return Path(path).read_text() if Path(path).is_file() else ""


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        print("ratchets: self-test ok")
        return 0
    if len(sys.argv) != 2:
        print(__doc__.split("\n\n")[0], file=sys.stderr)
        return 2
    ref, bad, near_files, head_all = sys.argv[1], [], {}, None
    if subprocess.run(["git", "rev-parse", "--verify", "--quiet", ref + "^{commit}"], capture_output=True).returncode:
        print(f"ratchets: no base commit {ref} (fetch it: the checkout needs fetch-depth 0)", file=sys.stderr)
        return 2
    merge_base = subprocess.run(["git", "merge-base", ref, "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
    # -z: a non-ASCII path comes as it is, not quoted ("changelog.d/\303\251.md")
    diff = subprocess.run(["git", "diff", "-z", "--name-status", "--no-renames", merge_base, "HEAD"],
                          capture_output=True, text=True, check=True).stdout.split("\0")[:-1]
    bad += changelog_verdict(list(zip(diff[0::2], diff[1::2])))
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
                near_files[p] = (size(Path(p)), cap)
                if size(Path(p)) > cap:
                    bad.append(f"file size: {p}: {size(Path(p))} lines, allowed {cap}")
        bad += [f"{SIZES} raised {p}: to {n}, allowed {max(listed.get(p, 0), size(base / p))}"
                for p, n in sorted(size_counts(read(SIZES)).items()) if n > max(listed.get(p, 0), size(base / p))]
        # function sizes: the base's counter over both trees (no build; clippy's too_many_lines bar)
        if (base / "scripts/fn-sizes.py").is_file():
            counter = base / "scripts/fn-sizes.py"
            # every head function with its count, when the base's counter can list them (`--all`); an older one cannot,
            # and the rule then reads the long ones only, as before
            every = "--all" in counter.read_text()

            def fns(root, *flags):
                run = subprocess.run([sys.executable, "-I", str(counter), *flags, str(root)],
                                     capture_output=True, text=True)
                if run.returncode:  # fail closed, with the counter's own words
                    bad.append(f"fn-sizes.py failed on {root}: {run.stderr.strip()[-400:]}")
                    return None
                return {l.split()[1]: int(l.split()[0]) for l in run.stdout.splitlines()}
            listed_fns = {k: int(n) for n, k in (l.split() for l in lines(read(base / FNS)))}
            listed_head = {k: int(n) for n, k in (l.split() for l in lines(read(FNS)))}
            head_all = (fns(Path("."), "--all") or {}) if every else None
            head_fns = {k: n for k, n in head_all.items() if n > FN_LIMIT} if every else (fns(Path(".")) or {})
            bad += fn_verdicts(listed_fns, fns(base) or {}, head_fns, listed_head, head_all)
        # test deadlines: the base's counter over both trees; the total may only fall
        if (base / "scripts/test-deadlines.py").is_file():
            def deadlines(root):
                run = subprocess.run([sys.executable, "-I", str(base / "scripts/test-deadlines.py"), str(root)],
                                     capture_output=True, text=True)
                if run.returncode:  # fail closed, with the counter's own words
                    bad.append(f"test-deadlines.py failed on {root}: {run.stderr.strip()[-400:]}")
                    return {}
                return {p: int(n) for n, p in (l.split(None, 1) for l in run.stdout.splitlines()) if n != "total"}
            head_d, base_d = deadlines(Path(".")), deadlines(base)
            total = lambda text: int((lines(text) or ["0"])[0])  # noqa: E731
            allowed = max(total(read(base / DEADLINES)), sum(base_d.values()))
            if sum(head_d.values()) > allowed:
                rose = [f"{p} {n} (was {base_d.get(p, 0)})" for p, n in sorted(head_d.items()) if n > base_d.get(p, 0)]
                bad.append(f"test deadlines: {sum(head_d.values())} hand-written `Instant::now() +` deadlines in "
                           f"tests, allowed {allowed}; rose in: {', '.join(rose)}")
            if total(read(DEADLINES)) > allowed:
                bad.append(f"{DEADLINES} raised to {total(read(DEADLINES))}, allowed {allowed}")
        touched = set(subprocess.run(["git", "diff", "--name-only", ref], capture_output=True, text=True,
                                     check=True).stdout.splitlines())
    for n in near_limit(touched, near_files, head_all or {}):
        print(f"ratchets: {n}")
    for b in bad:
        print(f"ratchets: {b}", file=sys.stderr)
    if bad:
        print("ratchets failed: a baseline may only shrink, and no count may rise above its baseline or main's own "
              "(use a token from web/src/tokens.css; split a long file or move its tests to a sibling tests.rs; split a long function; wait in a test with home.rs wait_until)", file=sys.stderr)
        return 1
    print("ratchets: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
