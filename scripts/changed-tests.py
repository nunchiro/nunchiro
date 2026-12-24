#!/usr/bin/env python3
"""Choose and run the tests a change can break (entry: scripts/changed-tests.sh; tests/scenario/test_changed_tests.py).

The change: `git diff --no-renames` from the merge base with <base> (default origin/main), committed and uncommitted,
plus untracked files; or, to replay a past pull request, --files-from (one path a line) and --diff-from (its diff).
Rust (cargo-nextest filter expression):
  - a changed crates/<crate>/src file: the unit tests of its top-level module, `package(<crate>) & test(/^<top>::/)`.
    src/a/b.rs is module a::b, src/a/mod.rs and src/a.rs are a, unless a `#[path]` declares it; its top is a. The top,
    because unit tests live in a/tests.rs, a/tests/*.rs or a/b_tests.rs (a::tests::b::*, a::b_tests::*), not under a::b.
  - every integration test file (crates/*/tests/*.rs, `binary(<stem>)`) that names a changed module or its top-level
    module (the path as `a::b`, or in a `use` list after the crate name) or a `pub` item the diff's lines or hunk
    headers touch. For the CLI crate, which has no library, the test files that pass the module's name as a quoted
    command word: its own, and the core crate's that run the CLI (`cli::path()`).
  - a changed integration test file: that binary. A changed file under a tests/ folder or any other file a Rust file
    names (its file name inside crates/, its path outside): the binaries and modules whose text names it.
  - a core change under src/api (requests and replies, which cross the socket): every CLI integration test.
  - the whole set, with the reason, when every test depends on the file: Cargo.toml, Cargo.lock, rust-toolchain.toml,
    .cargo/, scripts/nextest.toml, scripts/test.sh, a crate's build.rs, src/lib.rs or src/main.rs, a test helper
    module that more than 10 test files declare (counted, not listed) and what it declares, and a module or item that
    more than a third of the integration test files name (the text match cannot tell them apart).
Window code: scripts/web-only.sh and scripts/docs-only.sh exit 0 means no Rust tests; the specs whose name, imports, or
quoted labels match a changed web/src folder or nearby i18n key (and the changed specs) are printed with the core-set entries among them, run with --web.
scripts/check-app.sh --needed says when the app crate check applies; printed, run with --app.
Scenario tests: the tests/scenario/test_*.py that name a changed path or file name (or import a changed helper).
Tests that read whole source folders, which no changed file names: SCANS (Rust, by the folders each reads; all of them
on a `scans:` line when the choice is the whole set) and SCENARIO_SCANS (scenario tests, with every change).
Blind spots: printed with every choice (BLIND below).
"""
import argparse, json, os, re, subprocess, sys, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
WHOLE = re.compile(r"(Cargo\.toml|Cargo\.lock|rust-toolchain\.toml|\.cargo/.*|scripts/nextest\.toml|scripts/test\.sh"
                   r"|crates/[^/]+/(Cargo\.toml|build\.rs|src/lib\.rs|src/main\.rs))")
SHARED = 10  # a helper module more test files than this declare is shared by all
ITEM = re.compile(r"\bpub\s+(?:(?:async|const|unsafe|extern\s+\"C\")\s+)*(?:fn|struct|enum|const|static|type|trait|mod)"
                  r"\s+([A-Za-z_][A-Za-z0-9_]*)")
MOD_DECL = re.compile(r'(?:#\[path\s*=\s*"([^"]+)"\]\s*)?(?:pub(?:\([a-z]+\))?\s+)?mod\s+([a-z_0-9]+)\s*;')
BLIND = ("not chosen: a test that reaches a changed module only through another module (no call graph); items a macro "
         "makes; behaviour that crosses the socket beyond src/api (a core change that breaks a CLI test in the other "
         "crate); window specs that reach a changed file through another one unless they hold a label the change sits "
         "next to; a Rust test that reads one named source file of another module. The merge queue runs everything.")
CORE_SRC = "crates/nunchiro-core/src/"
# (paths a test reads, crate, test name). tests/scenario/test_changed_tests.py fails when a Rust test that reads a source
# folder is missing here.
SCANS = (
    ((CORE_SRC,), "nunchiro-core", "process::tests::core_commands_are_made_by_command"),
    ((CORE_SRC,), "nunchiro-core", "sessions::tests::internal_launch_tests::every_start_site_is_listed"),
    ((CORE_SRC, "crates/nunchiro/src/hook.rs", "crates/nunchiro-safety/src/"), "nunchiro-core",
     "gate_memory_tests::no_gate_reads_bot_memory"),
    ((CORE_SRC,), "nunchiro-core", "libs::core_makes_no_other_network_call"),
    ((CORE_SRC,), "nunchiro-core", "pr_live::core_makes_no_other_network_call"),
    ((CORE_SRC + "http/",), "nunchiro-core", "http_auth::server_never_binds_beyond_loopback"),
    (("helper/Sources/",), "nunchiro-core", "hands::gate::tests::every_job_of_the_helper_is_in_the_table"),
    (("helper/Sources/",), "nunchiro-core", "hands::gate::tests::every_write_call_of_the_helper_asks_its_gate"),
    (("web/src/widgets/", "web/src/webwidgets/", "web/src/approval/PermissionSheet.tsx"), "nunchiro-core",
     "widgets_run::widgets_api_enumeration"),
    (("crates/nunchiro-safety/src/", "crates/nunchiro-vocab/src/"), "nunchiro-safety",
     "purity_proof_bans_unsafe_and_io"),
)
SCENARIO_SCANS = tuple(f"tests/scenario/test_{n}.py" for n in (
    "no_inline_skips", "outbound_hosts", "rust_no_ignored", "rust_test_files"))
LABEL_USE = re.compile(r"""\bt\(\s*['"]([\w.-]+)['"]""")
LABEL_TEXT = re.compile(r"""^\s*['"]([\w.-]+)['"]\s*:\s*(['"])(.+?)\2\s*,?\s*$""")
COMMON = 15  # a label more specs than this hold cannot tell them apart


def git(*args, cwd=None):
    return subprocess.run(["git", "-c", "core.quotepath=off", *args], cwd=cwd, capture_output=True, text=True,
                          check=True).stdout


def module_of(path, declared={}):
    """crates/<crate>/src/... -> (crate, module path segments); [] is the crate root. `declared` (Tree) names a file that
    another file joins with `#[path]`; every other file has the name of its path."""
    if path in declared:
        parent, name = declared[path]
        crate, segs = module_of(parent, declared)
        return crate, [*segs, name]
    parts = path.split("/")
    segs = parts[3:]
    segs[-1] = segs[-1][:-3]
    if segs[-1] == "mod":
        segs.pop()
    if segs in (["lib"], ["main"]):
        segs = []
    if segs in (["lib_tests"], ["main_tests"]):  # the crate root declares them `#[path = ...] mod tests;`
        segs = ["tests"]
    return parts[1], segs


def norm(p):
    return os.path.normpath(p).replace(os.sep, "/")


class Tree:
    """The checkout's integration test files and shared helpers, read once."""

    def __init__(self):
        self.tests = sorted(str(p) for p in Path("crates").glob("*/tests/*.rs") if p.name != "joined.rs")
        self.joined = {norm(os.path.join(j.parent, path)) for j in Path("crates").glob("*/tests/joined.rs")
                       for path, _ in MOD_DECL.findall(j.read_text(errors="replace")) if path}
        self.srcs = sorted(str(p) for p in Path("crates").glob("*/src/**/*.rs"))
        self.text = {f: Path(f).read_text(errors="replace") for f in self.tests + self.srcs}
        self.declared = {norm(os.path.join(os.path.dirname(f), path)): (f, name) for f in self.srcs
                         for path, name in MOD_DECL.findall(self.text[f]) if path}
        self.shared = self._shared()

    def _decls(self, f):
        d = os.path.dirname(f)
        top = os.path.basename(d) == "tests" or f.endswith("mod.rs")
        for path, name in MOD_DECL.findall(Path(f).read_text(errors="replace")):
            if path:
                yield norm(os.path.join(d, path))
            else:
                base = d if top else os.path.join(d, Path(f).stem)
                yield norm(os.path.join(base, name + ".rs"))
                yield norm(os.path.join(base, name, "mod.rs"))

    def _shared(self):
        count = {}
        for f in self.tests:
            for h in set(self._decls(f)):
                count[h] = count.get(h, 0) + 1
        todo = [h for h, n in count.items() if n > SHARED and os.path.exists(h)]
        seen = set()
        while todo:
            h = todo.pop()
            if h not in seen:
                seen.add(h)
                todo += [x for x in self._decls(h) if os.path.exists(x)]
        return seen

    def term(self, f):
        whole = f"package({f.split('/')[1]}) & binary(joined)"
        if f in self.joined:
            return f"{whole} & test(/^{stem(f)}::/)"
        return whole if stem(f) == "joined" else f"binary({stem(f)})"

    def naming(self, pattern):
        rx = re.compile(pattern)
        return [f for f in self.tests if rx.search(self.text[f])]


def stem(f):
    return Path(f).stem


def file_diffs(diff):
    """{path: changed lines and hunk headers} of a unified diff."""
    out, cur = {}, None
    for line in diff.splitlines():
        m = re.match(r"diff --git a/(.*) b/(.*)", line)
        if m:
            cur = m.group(2)
            out[cur] = []
        elif cur and (line.startswith("@@") or line[:1] in "+-") and not line.startswith(("+++", "---")):
            out[cur].append(line)
    return out


def choose_rust(files, diffs, tree, say):
    """(expression, reasons); expression "all()" for the whole set, "none" for nothing."""
    whole, binaries, units, why = [], set(), set(), []
    third = len(tree.tests) / 3
    todo, seen = list(files), set()
    while todo:
        f = todo.pop(0)
        if f in seen:
            continue
        seen.add(f)
        if WHOLE.fullmatch(f) and f in files:  # a lib.rs or main.rs reached by name: its root unit tests below
            whole.append(f"{f}: every test depends on it")
        elif f in tree.shared:
            whole.append(f"{f}: a test helper more than {SHARED} test files declare")
        elif re.fullmatch(r"crates/[^/]+/tests/[^/]+\.rs", f):
            binaries.add(tree.term(f))
            why.append(f"{tree.term(f)}: the test file changed")
        elif re.fullmatch(r"crates/[^/]+/src/.+\.rs", f):
            crate, segs = module_of(f, tree.declared)
            if not segs:
                units.add((crate, "tests"))
                why.append(f"{crate} tests::: {f} holds the crate root's unit tests")
                continue
            mod = "::".join(segs)
            units.add((crate, segs[0]))
            why.append(f"{crate} {segs[0]}::: unit tests of {f} (module {mod})")
            if crate == "nunchiro":  # the CLI crate has no library: its tests (and core CLI tests) run the command
                for t in tree.naming(r'"%s"' % re.escape(segs[-1])):
                    if t.startswith("crates/nunchiro/") or "cli::path()" in tree.text[t]:
                        binaries.add(tree.term(t))
                        why.append(f"{tree.term(t)}: runs the `{segs[-1]}` command ({f})")
                continue
            ident = crate.replace("-", "_")
            wide = False
            for part in {tuple(segs[:1]), tuple(segs)}:  # the module and its top-level module
                path_rx = r"::(?:\{[^}]*?\b)?".join(map(re.escape, part))
                names = tree.naming(r"\b%s::(?:\{[^}]*?\b)?%s\b|\b%s::" % (ident, path_rx, path_rx))
                if len(names) > third:
                    whole.append(f"{f}: module {'::'.join(part)} is named by {len(names)} of {len(tree.tests)} test "
                                 "files; the text match cannot tell them apart")
                    wide = True
                for t in names:
                    binaries.add(tree.term(t))
                    why.append(f"{tree.term(t)}: names module {'::'.join(part)}")
            if wide:
                continue
            items = sorted({m for line in diffs.get(f, []) for m in ITEM.findall(line)})
            for item in items:
                hits = tree.naming(r"\b%s\b" % re.escape(item))
                if len(hits) > third:
                    whole.append(f"{f}: item {item} is named by {len(hits)} of {len(tree.tests)} test files; the "
                                 "text match cannot tell them apart")
                    continue
                for t in hits:
                    binaries.add(tree.term(t))
                    why.append(f"{tree.term(t)}: names {item} ({f})")
            if crate == "nunchiro-core" and segs[0] == "api":  # requests and replies cross the socket
                for t in tree.tests:
                    if t.startswith("crates/nunchiro/"):
                        binaries.add(tree.term(t))
                why.append(f"every CLI integration test: {f} is a request or reply type")
        else:  # any other file: the Rust files whose text names it
            key = os.path.basename(f) if f.startswith("crates/") else f
            for r in tree.tests + tree.srcs:
                if key in tree.text[r] and r not in seen:
                    why.append(f"{r} names {key}")
                    todo.append(r)
    for w in whole:
        say(f"whole set: {w}")
    if whole:
        return "all()"
    for w in sorted(set(why)):
        say(f"  {w}")
    terms = [f"package({c}) & test(/^{m}::/)" for c, m in sorted(units)]
    terms += sorted(binaries)
    return " | ".join(f"({t})" if "&" in t else t for t in terms) or "none"


def scans(files=None):
    """The terms of the SCANS that read one of `files`; of all SCANS without `files`."""
    return [f"(package({crate}) & test(={name}))" for paths, crate, name in SCANS
            if files is None or any(f.startswith(paths) for f in files)]


def hunk_lines(diff):
    """{path: changed lines and their context lines} of a unified diff."""
    out, cur = {}, None
    for line in diff.splitlines():
        m = re.match(r"diff --git a/(.*) b/(.*)", line)
        if m:
            cur = m.group(2)
            out[cur] = []
        elif cur and line[:1] in "+- " and not line.startswith(("+++", "---")):
            out[cur].append(line[1:])
    return out


def labels(files, diff, text, say):
    """Specs that hold, as a quoted string, the English text of an i18n key on or next to a changed window line."""
    english = {}
    for p in sorted(Path("web/src/i18n/areas").glob("*.ts")) if Path("web/src/i18n/areas").is_dir() else []:
        for line in p.read_text(errors="replace").splitlines():
            m = LABEL_TEXT.match(line)
            if m:
                # First language wins (`en` comes first in every area file; never let later locales overwrite English).
                english.setdefault(m.group(1), m.group(3))
    near = hunk_lines(diff)
    chosen = set()
    for f in files:
        if not f.startswith("web/src/"):
            continue
        for key in sorted({k for line in near.get(f, []) for k in LABEL_USE.findall(line)}):
            label = english.get(key, "")
            if len(label) < 6:
                continue
            hits = [s for s, t in text.items() if f"'{label}'" in t or f'"{label}"' in t]
            if len(hits) > COMMON:
                say(f"  label {label!r} ({key}): held by {len(hits)} specs, too common to choose by")
                continue
            chosen.update(hits)
    return chosen


def choose_web(files, diff="", say=print):
    specs = set()
    tests = sorted(Path("web/tests").glob("*.spec.ts")) if Path("web/tests").is_dir() else []
    text = {str(s): s.read_text(errors="replace") for s in tests}
    for f in files:
        if re.fullmatch(r"web/tests/[^/]+\.spec\.ts", f):
            specs.add(f)
        elif f.startswith("web/src/"):
            rel = os.path.dirname(f[len("web/src/"):])
            folder = os.path.basename(rel) if rel else Path(f).stem
            for s, t in text.items():
                name = os.path.basename(s)
                if f"src/{rel + '/' if rel else Path(f).stem}" in t or name.lower().startswith(folder.lower()):
                    specs.add(s)
        elif f.startswith("web/tests/"):
            for s, t in text.items():
                if os.path.basename(f) in t or Path(f).stem in t:
                    specs.add(s)
    specs |= labels(files, diff, text, say)
    core = []
    if specs and Path("web/tests/core-set.txt").is_file():
        for line in Path("web/tests/core-set.txt").read_text().splitlines():
            if line and not line.startswith("#") and "web/tests/" + line.split(" | ")[0] in specs:
                core.append(line)
    return sorted(specs), core


def choose_scenario(files):
    out = {s for s in SCENARIO_SCANS if os.path.isfile(s)}
    for s in sorted(Path("tests/scenario").glob("test_*.py")) if Path("tests/scenario").is_dir() else []:
        s = str(s)
        t = Path(s).read_text(errors="replace")
        for f in files:
            if f == s or f in t or (os.path.basename(f) in t and not f.endswith(".py")) or (
                    f.startswith("tests/scenario/") and re.search(r"(import|from)\s+%s\b" % re.escape(stem(f)), t)):
                out.add(s)
    return sorted(out)


def shortcut(script, base):
    return subprocess.run(["sh", str(HERE / script), base], capture_output=True).returncode == 0


def listed(*expr):
    """The tests `cargo nextest list` would run (builds the test binaries)."""
    out = subprocess.run(["sh", str(HERE / "test.sh"), "cargo", "nextest", "list", "--config-file",
                          "scripts/nextest.toml", "--message-format", "json", *expr], capture_output=True, text=True)
    if out.returncode:
        sys.stderr.write(out.stderr[-3000:])
        sys.exit(out.returncode)
    return sum(case["filter-match"]["status"] == "matches" and not case.get("ignored")
               for suite in json.loads(out.stdout)["rust-suites"].values() for case in suite["testcases"].values())


def count(expr):
    """(chosen, whole set). Two lists: with -E, nextest leaves out the binaries the expression excludes."""
    return listed("-E", expr), listed()


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("base", nargs="?", default="origin/main")
    ap.add_argument("--print", action="store_true", help="choose and print, run nothing")
    ap.add_argument("--web", action="store_true", help="also run the chosen window specs")
    ap.add_argument("--app", action="store_true", help="also run the app check when it applies")
    ap.add_argument("--files-from", help="replay: the changed paths, one a line")
    ap.add_argument("--diff-from", help="replay: the change's unified diff")
    a = ap.parse_args()
    sys.stdout.reconfigure(line_buffering=True)  # our lines before the test runners' output
    os.chdir(git("rev-parse", "--show-toplevel").strip())
    replay = a.files_from is not None
    if replay:
        files = sorted({l for l in Path(a.files_from).read_text().splitlines() if l})
        diff = Path(a.diff_from).read_text() if a.diff_from else ""
        dirty = True
    else:
        base = git("merge-base", a.base, "HEAD").strip()
        tracked = git("diff", "--no-renames", "--name-only", "-z", base).split("\0")
        untracked = git("ls-files", "--others", "--exclude-standard", "-z").split("\0")
        files = sorted({f for f in tracked + untracked if f})
        diff = git("diff", "--no-renames", base)
        for f in untracked:
            if f.endswith(".rs"):
                diff += f"diff --git a/{f} b/{f}\n" + "".join("+" + l + "\n" for l in Path(f).read_text().splitlines())
        dirty = bool(git("status", "--porcelain"))
    if not files:
        print(f"changed-tests: nothing changed since {a.base}; no tests run")
        return 0
    print(f"changed-tests: {len(files)} changed file(s)" + ("" if replay else f" since {a.base} ({base[:10]})"))
    for f in files:
        print(f"  {f}")
    say = print
    if replay:
        rust = choose_rust(files, file_diffs(diff), Tree(), say)
    elif not dirty and shortcut("docs-only.sh", a.base):
        print("rust: none (scripts/docs-only.sh: only docs no build or test reads)")
        rust = "none"
    elif not dirty and shortcut("web-only.sh", a.base):
        print("rust: none (scripts/web-only.sh: only window code no Rust file reads)")
        rust = "none"
    else:
        rust = choose_rust(files, file_diffs(diff), Tree(), say)
    scanned = scans(files)
    if rust == "all()":
        print("scans: " + " | ".join(scans()))
    elif scanned:
        print(f"  {len(scanned)} test(s) that read a whole source folder with a changed file (SCANS)")
        rust = " | ".join(([] if rust == "none" else [rust]) + scanned)
    print(f"nextest: {rust}")
    specs, core = choose_web(files, diff)
    print("web: " + (" ".join(specs) or "none"))
    for c in core:
        print(f"  core set: {c}")
    if specs:
        print("  run: cd web && pnpm exec playwright test --project=chromium " +
              " ".join(os.path.basename(s) for s in specs))
    scen = choose_scenario(files)
    print("scenario: " + (" ".join(scen) or "none"))
    app = False
    if not replay:
        app = subprocess.run(["sh", str(HERE / "check-app.sh"), "--needed", a.base], capture_output=True).returncode == 0
        print("app: " + ("sh scripts/check-app.sh (an app input changed)" if app else "none"))
    if rust == "none":
        print("rust: no Rust test chosen; the merge queue runs all")
    print(f"blind spots: {BLIND}")
    if a.print:
        return 0

    def tested(*cmd, cwd=None):  # every runner through scripts/test.sh: no session variables, no owner home
        return subprocess.run(["sh", str(HERE / "test.sh"), *cmd], cwd=cwd).returncode

    rc = 0
    if rust != "none":
        n, m = count(rust)
        print(f"rust: {n} tests chosen of {m} in the whole set ({100 * n / max(m, 1):.1f}%)")
        if n == 0:  # nextest fails a run that has no tests
            print(f"rust: 0 tests chosen; nothing run; the merge queue runs all {m}")
        else:
            t = time.monotonic()
            r = tested("cargo", "nextest", "run", "--config-file", "scripts/nextest.toml", "-E", rust)
            print(f"rust: exit {r} in {time.monotonic() - t:.0f} s; not run: the other {m - n} tests; "
                  "the merge queue runs them")
            rc = rc or r
    if scen:
        r = tested("python3", "-B", "-m", "unittest", *scen)
        print(f"scenario: exit {r}")
        rc = rc or r
    if specs and a.web:
        r = tested("pnpm", "exec", "playwright", "test", "--project=chromium", *[os.path.basename(s) for s in specs],
                   cwd="web")
        print(f"web: exit {r}")
        rc = rc or r
    if app and a.app:
        r = tested("sh", str(HERE / "check-app.sh"))
        print(f"app: exit {r}")
        rc = rc or r
    return rc


if __name__ == "__main__":
    sys.exit(main())
