#!/usr/bin/env python3
"""CI lint stage: the ratchets of scripts/ and architecture/ against a base commit (a pull request's base, or the
commit before a main tip). Run from the repository root:  python3 -B .github/scripts/ratchets.py BASE_REF
CI runs the base commit's copy of this file, and everything it judges by comes from the base commit too (the
baselines, the raw-literal counter scripts/raw-literals.sh, the scorecard's source-file pattern, and the architecture
checkers), so a change cannot loosen its own gate; only the counted files come from the checkout.

1. No baseline gains a line or a higher count: scripts/dead-click.baseline, scripts/noop-click.baseline and
   scripts/overlap.baseline only lose lines (the browser scans that read them run in the web job's core set; the no-op
   scan runs in the weekly full run, full.yml); a number in scripts/raw-literals.baseline or scripts/file-sizes.baseline
   may rise only as far as the base commit's own count, which the gate allows anyway (catching the file up with main).
2. No raw-literal count (scripts/raw-literal-ratchet.sh) and no source file's line count (scripts/file-size-ratchet.sh)
   rises above the larger of its base baseline number and the base commit's own count: main may already be over a
   baseline (that is its own fix), but no change makes it worse.
Exit 0 pass, 1 a ratchet failed, 2 usage or no such base commit.
3. No Rust function in source (scripts/fn-sizes.py, clippy::too_many_lines' 100 code lines) passes 100 code
   lines, or its baseline number (architecture/fn-sizes.baseline keyed by path::Type::name, or legacy
   scripts/fn-sizes.baseline), or the base commit's own count. A function moved to another file keeps its cap: an
   unlisted long function is accepted when the base had a function of the same name over the limit at another path that
   is gone there in the head, at most that entry's cap; each base entry is claimed once. The baseline's entry may move
   with it in the same change (renamed to the new path, the old one gone).
4. The total of hand-written deadlines in Rust tests (scripts/test-deadlines.py: `Instant::now() + ...`) does not rise
   above the larger of scripts/test-deadlines.baseline and the base commit's own total. New waits use the shared
   `wait_until`/`wait_for` in crates/nunchiro-core/tests/fixtures/home.rs.
5. CHANGELOG.md changes only in a fold (scripts/changelog-fold.py): a changelog.d/ fragment deleted or a version file
   changed, and nothing else changed outside the version files and changelog.d/. Every other change adds its line as
   changelog.d/<slug>.md, so open pull requests no longer conflict on the same lines under "## Next". changelog.d/ holds
   only README.md, .gitkeep and top-level lowercase <slug>.md files: the fold skips any other name.
6. Architecture ratchets (scripts/arch-edges.py and scripts/arch-ratchet.py): crates/nunchiro-core layer back edges
   and production `use super::*` (architecture/layers.toml, architecture/back-edges.baseline), inline #[cfg(test)]
   line counts with 50-line cap for new bodies (architecture/inline-tests.baseline), #[path] restrictions
   (architecture/path-attr.baseline), structural metrics R3/R4/R5/R7/R8/R11 (architecture/metrics.baseline), and R1
   registration-tax warnings (report-only).
Tighten-on-shrink (failure, exit 1): shrinking a touched baselined file (`scripts/file-sizes.baseline`), a touched
baselined function (`architecture/fn-sizes.baseline` / `scripts/fn-sizes.baseline`), or any `architecture/*.baseline`
entry without lowering/removing the baseline entry in the same PR fails the gate.
Not a failure: a "near limit" line for each source file the change touches within 40 lines of its cap and each function
in such a file within 5 lines of the 100-line limit.
Self-test (no repository needed): python3 -B .github/scripts/ratchets.py --self-test
"""
import importlib.util, io, re, subprocess, sys, tarfile, tempfile
from pathlib import Path

SETS = ("scripts/dead-click.baseline", "scripts/noop-click.baseline", "scripts/overlap.baseline")
RAW, SIZES = "scripts/raw-literals.baseline", "scripts/file-sizes.baseline"
FNS, ARCH_FNS, FN_LIMIT = "scripts/fn-sizes.baseline", "architecture/fn-sizes.baseline", 100  # scripts/fn-sizes.py
DEADLINES = "scripts/test-deadlines.baseline"  # scripts/test-deadlines.py
LAYERS, BACK_EDGES = "architecture/layers.toml", "architecture/back-edges.baseline"
LIMIT = 2000  # scripts/file-size-ratchet.sh
NEAR_FILE, NEAR_FN = 40, 5  # headroom that earns a "near limit" line
# what a version pull request changes besides CHANGELOG.md and the folded fragments (as Version 0.1.1 did)
VERSION_FILES = {"Cargo.toml", "Cargo.lock", "app/src-tauri/Cargo.toml", "app/src-tauri/Cargo.lock",
                 "app/src-tauri/tauri.conf.json"}


def changelog_verdict(changes):
    """Rule 5 over `git diff -z --name-status --no-renames` rows (status, path). Returns the failures."""
    bad = [f"{p}: a file in changelog.d/ is README.md, .gitkeep or a fragment <short-slug>.md (lowercase a-z, 0-9, "
           "hyphens)" for s, p in changes if s != "D" and p.startswith("changelog.d/")
           and not re.fullmatch(r"changelog\.d/(README\.md|\.gitkeep|[a-z0-9][a-z0-9-]*\.md)", p)]
    paths = {p for _, p in changes}
    if "CHANGELOG.md" not in paths:
        return bad
    folded = any(s == "D" and p.startswith("changelog.d/") and p.endswith(".md") and p != "changelog.d/README.md"
                 for s, p in changes)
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


def fn_path(key):
    """File path portion of `path::name` or `path::Type::name`."""
    return key.split("::", 1)[0]


def fn_verdicts(listed, base_fns, head_fns, listed_head, head_all=None, baseline_name=FNS):
    """Rule 3 over plain maps (`path::Type::name` or `path::name` -> code lines): `listed` and `base_fns` are the
    base's baseline and counts, `head_fns` and `listed_head` the head's. Returns the failures. A head key over its cap
    that is new at its path may claim one base entry of the same name over the limit whose path is gone in the head
    (`moved`), at most that entry's cap; the head baseline may list the claimed key in place of the old one, never
    above that cap. `head_all` is every head function with its count (`fn-sizes.py --all`): an entry is gone only when
    no function with that key is left at its path at all, so trimming one below the limit frees nothing for a copy."""
    cap_of = lambda k: max(listed.get(k, 0), base_fns.get(k, 0))  # noqa: E731
    present = head_all if head_all is not None else head_fns
    gone = sorted(k for k in set(listed) | set(base_fns)
                  if k not in present and max(listed.get(k, 0), base_fns.get(k, 0)) > FN_LIMIT)
    claims, bad = {}, []

    def claim(k, n):
        name = k.rsplit("::", 1)[-1]
        free = [e for e in gone if e.rsplit("::", 1)[-1] == name and e not in claims.values()
                and fn_path(e) != fn_path(k)]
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
        if moved and moved not in listed_head:
            allowed = max(allowed, cap_of(moved))
        if n > allowed:
            bad.append(f"{baseline_name} raised {k}: to {n}, allowed {allowed}")
    return bad


def near_limit(touched, files, fns):
    """The non-failing headroom lines: `files` maps path -> (lines, cap), `fns` maps `path::[Type::]name` -> code lines;
    only paths in `touched` count, and only ones still within their cap (over it is a failure, reported elsewhere)."""
    out = [f"near limit: {p}: {n} lines, cap {cap}" for p, (n, cap) in sorted(files.items())
           if p in touched and cap - NEAR_FILE <= n <= cap]
    out += [f"near limit: function {k}: {n} code lines, limit {FN_LIMIT}" for k, n in sorted(fns.items())
            if fn_path(k) in touched and FN_LIMIT - NEAR_FN <= n <= FN_LIMIT]
    return out


def tighten_failures(touched, files, listed_files, fns, listed_fns, fn_baseline=FNS):
    """Tighten-on-shrink failures for touched files and functions that dropped below their listed baseline."""
    out = []
    for p, cap in sorted(listed_files.items()):
        if p not in touched:
            continue
        n = files[p][0] if p in files else 0
        if n < cap:
            action = (f"remove `{p}` from {SIZES}" if n == 0 else
                      f"lower `{p}` to {n} (or remove if <= {LIMIT}) in {SIZES}" if n <= LIMIT else
                      f"lower `{p}` to {n} in {SIZES}")
            out.append(f"tighten baseline ({SIZES}): {p} shrank to {n} lines (baseline {cap}); {action}")
    for k, cap in sorted(listed_fns.items()):
        if fn_path(k) not in touched:
            continue
        n = fns.get(k, 0)
        if n < cap:
            action = f"remove `{k}` from {fn_baseline}" if n <= FN_LIMIT else f"lower `{k}` to {n} in {fn_baseline}"
            out.append(f"tighten baseline ({fn_baseline}): {k} shrank to {n} code lines (baseline {cap}); {action}")
    return out


def layer_rank_changes(base_layers, head_layers):
    """Return failures if any module present in base_layers changed its layer rank in head_layers."""
    bad = []
    for mod, (bl, br) in sorted(base_layers.items()):
        if mod in head_layers:
            hl, hr = head_layers[mod]
            if hr != br:
                bad.append(f"{LAYERS}: module `{mod}` moved from {bl} (rank {br}) to {hl} (rank {hr}); "
                           f"layer reassignment requires updating the base gate")
    return bad


def self_test():
    near = near_limit({"a.rs", "b.rs"}, {"a.rs": (1960, 2000), "b.rs": (1959, 2000), "c.rs": (1999, 2000), "d.rs": (2001, 2000)},
                      {"a.rs::Foo::f": 95, "a.rs::g": 94, "a.rs::h": 101, "c.rs::f": 100})
    assert near == ["near limit: a.rs: 1960 lines, cap 2000", "near limit: function a.rs::Foo::f: 95 code lines, limit 100"], near
    tighten = tighten_failures(
        {"a.rs", "del.rs"}, {"a.rs": (1800, 1900), "b.rs": (1700, 1900)},
        {"a.rs": 1900, "b.rs": 1900, "del.rs": 2100},
        {"a.rs::Foo::f": 120, "b.rs::g": 110}, {"a.rs::Foo::f": 150, "a.rs::gone": 130, "b.rs::g": 150}, ARCH_FNS,
    )
    assert len(tighten) == 4, tighten
    assert "a.rs shrank to 1800" in tighten[0] and "del.rs shrank to 0" in tighten[1], tighten
    assert "a.rs::Foo::f shrank to 120" in tighten[2] and "a.rs::gone shrank to 0" in tighten[3], tighten
    # Tightened baselines pass
    assert tighten_failures(
        {"a.rs"}, {"a.rs": (1800, 1800)}, {"a.rs": 1800},
        {"a.rs::Foo::f": 120}, {"a.rs::Foo::f": 120}, ARCH_FNS,
    ) == []
    # layer_rank_changes: adding a new module is ok; moving an existing module across ranks fails
    assert layer_rank_changes({"store": ("L1", 1)}, {"store": ("L1", 1), "new_mod": ("L2", 2)}) == []
    moved_layer = layer_rank_changes({"store": ("L1", 1)}, {"store": ("L2", 2)})
    assert len(moved_layer) == 1 and "store" in moved_layer[0], moved_layer

    base = {"big.rs::Sessions::serve": 300, "big.rs::other": 150}
    listed = dict(base)
    # moved, same size, baseline entry moved too: passes
    head = {"small.rs::Sessions::serve": 300, "big.rs::other": 150}
    assert fn_verdicts(listed, base, head, {"small.rs::Sessions::serve": 300, "big.rs::other": 150}) == [], "moved same size"
    # same method name on a second type in the same file cannot hide behind the first type's cap
    same_file_second_type = {"big.rs::Sessions::serve": 300, "big.rs::Other::serve": 120, "big.rs::other": 150}
    assert fn_verdicts(listed, base, same_file_second_type, listed), "second type same method name must fail"
    # moved, and smaller, the baseline not yet renamed (old key kept): the function passes; the stale line is no rise
    assert fn_verdicts(listed, base, {"small.rs::Sessions::serve": 290, "big.rs::other": 150}, listed) == []
    # moved and grown: fails
    assert fn_verdicts(listed, base, {"small.rs::Sessions::serve": 301, "big.rs::other": 150}, listed), "moved and grown"
    # two copies of one moved function: the second fails
    two = fn_verdicts(listed, base, {"a.rs::serve": 300, "b.rs::serve": 300, "big.rs::other": 150}, listed)
    assert len(two) == 1 and "b.rs::serve" in two[0], two
    # a new function with an unrelated name: fails, even with a free base entry
    assert fn_verdicts(listed, base, {"small.rs::fresh": 120, "big.rs::other": 150}, listed), "unrelated name"
    # a function still at its path does not free its entry for a copy elsewhere
    assert fn_verdicts(listed, base, {"big.rs::Sessions::serve": 300, "x.rs::Sessions::serve": 200, "big.rs::other": 150}, listed)
    # the baseline cannot list the new key above the moved cap, nor list a key nothing claimed
    assert fn_verdicts(listed, base, head, {"small.rs::Sessions::serve": 301, "big.rs::other": 150}), "renamed entry raised"
    assert fn_verdicts(listed, base, {"big.rs::Sessions::serve": 300, "big.rs::other": 150},
                       {"big.rs::Sessions::serve": 300, "big.rs::other": 150, "c.rs::serve": 300}), "unclaimed entry"
    # trim and copy: the old one shrank under the limit but is still there, so its cap is not free for a copy
    trimmed = {"x.rs::Sessions::serve": 300, "big.rs::other": 150}
    assert fn_verdicts(listed, base, trimmed, listed, {**trimmed, "big.rs::Sessions::serve": 95}), "trim and copy"
    # with every head function known, a real move (none left at the old path) still passes
    assert fn_verdicts(listed, base, head, {"small.rs::Sessions::serve": 300, "big.rs::other": 150}, dict(head)) == []
    # the unchanged rules: a listed function may not grow; an unlisted one may not pass the limit
    assert fn_verdicts(listed, base, {"big.rs::Sessions::serve": 301, "big.rs::other": 150}, listed)
    assert fn_verdicts(listed, base, {"big.rs::Sessions::serve": 300, "big.rs::other": 150, "n.rs::f": 101}, listed)
    assert fn_verdicts(listed, base, {"big.rs::Sessions::serve": 300, "big.rs::other": 150}, listed) == []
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
    # when running inside the repository, also verify the companion architecture checkers' self-tests
    repo = Path(__file__).resolve().parents[2]
    for helper in ("scripts/arch-edges.py", "scripts/arch-ratchet.py"):
        p = repo / helper
        if p.is_file():
            r = subprocess.run([sys.executable, "-B", str(p), "--self-test"], capture_output=True, text=True)
            assert r.returncode == 0, f"{helper} --self-test failed: {r.stdout}{r.stderr}"


def read(path):
    return Path(path).read_text() if Path(path).is_file() else ""


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def main():
    if sys.argv[1:] == ["--self-test"]:
        self_test()
        print("ratchets: self-test ok")
        return 0
    if len(sys.argv) != 2:
        print(__doc__.split("\n\n")[0], file=sys.stderr)
        return 2
    ref, bad, near_files, head_all, head_fns_cur = sys.argv[1], [], {}, None, {}
    head_listed_files, head_listed_fns, active_fn_baseline = {}, {}, FNS
    if subprocess.run(["git", "rev-parse", "--verify", "--quiet", ref + "^{commit}"], capture_output=True).returncode:
        print(f"ratchets: no base commit {ref} (fetch it: the checkout needs fetch-depth 0)", file=sys.stderr)
        return 2
    merge_base = subprocess.run(["git", "merge-base", ref, "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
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
        bad += [f"{RAW} raised {k}: to {n}, allowed {allowed.get(k, 0)}" for k, n in sorted(raw_counts(read(RAW)).items())
                if n > allowed.get(k, 0)]

        # file sizes: the base's source-file pattern (scorecard.py SOURCE, NOT_SOURCE), as the judge counts
        card = load_module("base_scorecard", base / "scripts/measure/scorecard.py")
        source = lambda p: card.SOURCE.search(p) and not card.NOT_SOURCE.search(p)  # noqa: E731
        size = lambda f: f.read_bytes().count(b"\n") if f.is_file() else 0  # noqa: E731
        listed = size_counts(read(base / SIZES))
        head_listed_files = size_counts(read(SIZES))
        for p in subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.splitlines():
            if source(p):
                cap = max(listed.get(p, LIMIT), size(base / p))
                near_files[p] = (size(Path(p)), cap)
                if size(Path(p)) > cap:
                    bad.append(f"file size: {p}: {size(Path(p))} lines, allowed {cap}")
        bad += [f"{SIZES} raised {p}: to {n}, allowed {max(listed.get(p, 0), size(base / p))}"
                for p, n in sorted(head_listed_files.items()) if n > max(listed.get(p, 0), size(base / p))]

        # function sizes: the base's counter over both trees (no build; clippy's too_many_lines bar)
        if (base / "scripts/fn-sizes.py").is_file():
            counter = base / "scripts/fn-sizes.py"
            every = "--all" in counter.read_text()

            def run_fns(script_path, root, *flags):
                run = subprocess.run([sys.executable, "-I", str(script_path), *flags, str(root)],
                                     capture_output=True, text=True)
                if run.returncode:
                    bad.append(f"fn-sizes.py failed on {root}: {run.stderr.strip()[-400:]}")
                    return None
                return {l.split()[1]: int(l.split()[0]) for l in run.stdout.splitlines()}

            if (base / ARCH_FNS).is_file():
                active_fn_baseline = ARCH_FNS
                listed_fns = {k: int(n) for n, k in (l.split() for l in lines(read(base / ARCH_FNS)))}
                head_listed_fns = {k: int(n) for n, k in (l.split() for l in lines(read(ARCH_FNS)))}
                head_all = (run_fns(counter, Path("."), "--all") or {}) if every else None
                head_fns = {k: n for k, n in head_all.items() if n > FN_LIMIT} if every else (run_fns(counter, Path(".")) or {})
                head_fns_cur = head_all if head_all is not None else head_fns
                bad += fn_verdicts(listed_fns, run_fns(counter, base) or {}, head_fns, head_listed_fns, head_all, ARCH_FNS)
                # legacy scripts/fn-sizes.baseline may never grow either
                leg_base = {k: int(n) for n, k in (l.split() for l in lines(read(base / FNS)))}
                leg_head = {k: int(n) for n, k in (l.split() for l in lines(read(FNS)))}
                bad += [f"{FNS} raised {k}: to {n}, allowed {leg_base.get(k, 0)}"
                        for k, n in sorted(leg_head.items()) if n > leg_base.get(k, 0)]
            else:
                listed_fns = {k: int(n) for n, k in (l.split() for l in lines(read(base / FNS)))}
                head_listed_fns = {k: int(n) for n, k in (l.split() for l in lines(read(FNS)))}
                head_all = (run_fns(counter, Path("."), "--all") or {}) if every else None
                head_fns = {k: n for k, n in head_all.items() if n > FN_LIMIT} if every else (run_fns(counter, Path(".")) or {})
                head_fns_cur = head_all if head_all is not None else head_fns
                bad += fn_verdicts(listed_fns, run_fns(counter, base) or {}, head_fns, head_listed_fns, head_all, FNS)
                # if the checkout introduces architecture/fn-sizes.baseline, check it against checkout's fn-sizes.py
                if Path(ARCH_FNS).is_file() and Path("scripts/fn-sizes.py").is_file():
                    arch_listed = {k: int(n) for n, k in (l.split() for l in lines(read(ARCH_FNS)))}
                    arch_head = run_fns(Path("scripts/fn-sizes.py"), Path(".")) or {}
                    for k, n in sorted(arch_head.items()):
                        if n > arch_listed.get(k, FN_LIMIT):
                            bad.append(f"function size ({ARCH_FNS}): {k}: {n} code lines, allowed {arch_listed.get(k, FN_LIMIT)}")

        # test deadlines: the base's counter over both trees; the total may only fall
        if (base / "scripts/test-deadlines.py").is_file():
            def deadlines(root):
                run = subprocess.run([sys.executable, "-I", str(base / "scripts/test-deadlines.py"), str(root)],
                                     capture_output=True, text=True)
                if run.returncode:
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

        # rule 6a: layer back edges & production `use super::*` (scripts/arch-edges.py)
        if (base / "scripts/arch-edges.py").is_file() and (base / LAYERS).is_file() and (base / BACK_EDGES).is_file():
            ae = load_module("base_arch_edges", base / "scripts/arch-edges.py")
            base_mod_layer, base_l_errs = ae.load_layers(base / LAYERS)
            head_layers_path = Path(LAYERS) if Path(LAYERS).is_file() else (base / LAYERS)
            head_mod_layer, head_l_errs = ae.load_layers(head_layers_path)
            bad += base_l_errs + head_l_errs + layer_rank_changes(base_mod_layer, head_mod_layer)
            base_edges, base_ss, _, _ = ae.scan_core(base, base / LAYERS)
            head_edges, head_ss, head_errs, head_ml = ae.scan_core(Path("."), head_layers_path)
            bad += head_errs
            bl_ss, bl_pairs = ae.parse_baseline(read(base / BACK_EDGES))
            allowed_ss = max(bl_ss, base_ss)
            allowed_pairs = dict(bl_pairs)
            for pair, refs in base_edges.items():
                allowed_pairs[pair] = max(allowed_pairs.get(pair, 0), refs)
            hl_ss, hl_pairs = ae.parse_baseline(read(BACK_EDGES)) if Path(BACK_EDGES).is_file() else (None, None)
            bad += ae.evaluate(head_edges, head_ss, head_ml, allowed_ss, allowed_pairs, hl_ss, hl_pairs)
        elif Path("scripts/arch-edges.py").is_file() and Path(LAYERS).is_file() and Path(BACK_EDGES).is_file():
            r = subprocess.run([sys.executable, "-B", "scripts/arch-edges.py", "--check", "."], capture_output=True, text=True)
            if r.returncode:
                bad += [l for l in r.stderr.splitlines() if l.strip()] or [f"arch-edges.py exited {r.returncode}"]

        # rule 6b: inline tests, #[path], structural metrics R3-R11, and R1 report-only warnings (scripts/arch-ratchet.py)
        if (base / "scripts/arch-ratchet.py").is_file() and (base / "architecture/metrics.baseline").is_file():
            r = subprocess.run(
                [sys.executable, "-I", str(base / "scripts/arch-ratchet.py"), "--check", "--base-dir", str(base), "."],
                capture_output=True, text=True,
            )
            for line in r.stdout.splitlines():
                if "warning:" in line:
                    print(f"ratchets: {line}")
            if r.returncode:
                bad += [l for l in r.stderr.splitlines() if l.strip()] or [f"arch-ratchet.py exited {r.returncode}"]
        elif Path("scripts/arch-ratchet.py").is_file() and Path("architecture/metrics.baseline").is_file():
            r = subprocess.run(
                [sys.executable, "-B", "scripts/arch-ratchet.py", "--check", "--base-ref", ref, "."],
                capture_output=True, text=True,
            )
            for line in r.stdout.splitlines():
                if "warning:" in line:
                    print(f"ratchets: {line}")
            if r.returncode:
                bad += [l for l in r.stderr.splitlines() if l.strip()] or [f"arch-ratchet.py exited {r.returncode}"]

        touched = set(subprocess.run(["git", "diff", "--name-only", ref], capture_output=True, text=True,
                                     check=True).stdout.splitlines())
    for n in near_limit(touched, near_files, head_all or {}):
        print(f"ratchets: {n}")
    bad += tighten_failures(touched, near_files, head_listed_files, head_fns_cur, head_listed_fns, active_fn_baseline)
    for b in bad:
        print(f"ratchets: {b}", file=sys.stderr)
    if bad:
        print("ratchets failed: a baseline may only shrink, and no count may rise above its baseline or main's own "
              "(use a token from web/src/tokens.css; split a long file or move its tests to a sibling tests.rs; split a long function; wait in a test with home.rs wait_until; respect architecture/layers.toml and architecture/*.baseline)", file=sys.stderr)
        return 1
    print("ratchets: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
