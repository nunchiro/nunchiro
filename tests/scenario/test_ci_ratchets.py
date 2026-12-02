"""The ratchets of scripts/ run in the pull-request gate (.github/scripts/ratchets.py from the lint job of ci.yml): no
baseline may gain a line or a higher count, and no count may rise above the larger of its baseline and the base
commit's own count. Fixtures on a throwaway git repo; no network."""
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COPY = ["scripts/raw-literals.sh", "scripts/raw-literal-ratchet.sh", "scripts/file-size-ratchet.sh",
        "scripts/measure/scorecard.py", ".github/scripts/ratchets.py"]


class Wired(unittest.TestCase):
    def test_every_baseline_is_guarded_by_a_gate_job(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        lint = ci.split("\n  lint:", 1)[1].split("\n  rust-build:", 1)[0]
        self.assertIn("git show HEAD^:.github/scripts/ratchets.py", lint, "the lint job runs the base commit's ratchets")
        self.assertIn("fetch-depth: 0", lint, "the ratchets read the base commit")
        script = (ROOT / ".github/scripts/ratchets.py").read_text()
        for base in sorted((ROOT / "scripts").glob("*.baseline")):
            self.assertIn(f"scripts/{base.name}", script, f"{base.name} is not guarded in the gate")
        # the browser ratchets run inside the web job's core set; their baselines only shrink (above)
        core = (ROOT / "web/tests/core-set.txt").read_text()
        for spec in ("dead-click.spec.ts", "overlap-check.spec.ts"):
            self.assertRegex(core, re.compile(rf"^{re.escape(spec)}$", re.M))

    @staticmethod
    def job(name):
        """One job's text of ci.yml, up to the next job."""
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        return re.split(r"\n  [a-z0-9-]+:\n", ci.split(f"\n  {name}:\n", 1)[1], maxsplit=1)[0]

    @staticmethod
    def steps(job):
        chunks = re.split(r"\n      - ", "\n" + re.split(r"\n    steps:(?: &\w+)?\n", job, maxsplit=1)[1])
        return [c for c in chunks if c.strip() and not all(l.lstrip().startswith("#") for l in c.strip().splitlines())]

    def test_auto_merge_starts_no_pull_request_run(self):
        # the `ready-ci` label decides readiness; a run at auto-merge enable retested the commit and cancelled the first
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        on = ci.split("\n  pull_request:\n", 1)[1].split("\n  merge_group:", 1)[0]
        types = re.search(r"^    types: \[(.*)\]$", on, re.M).group(1).split(", ")
        self.assertEqual(types, ["opened", "synchronize", "reopened", "labeled"])

    # What a pull request without `ready-ci` must change to run the macOS web job: window code, the core's protocol (its
    # API types, the published schema, the window's HTTP server) and the browser ratchets' baselines and check scripts.
    PR_WEB_PATHS = ["web", "crates/nunchiro-core/src/api.rs", "crates/nunchiro-core/src/api", "crates/nunchiro-core/src/http",
                    "docs/api", "scripts/dead-click.baseline", "scripts/dead-click-check.sh", "scripts/overlap.baseline",
                    "scripts/overlap-check.sh"]

    def test_an_unready_pull_request_runs_the_macos_web_job_only_when_what_its_specs_read_changed(self):
        changes = self.job("changes")
        webtests = next(s for s in self.steps(changes) if s.startswith("id: webtests"))
        needed = re.search(r'git diff --quiet "origin/\$BASE\.\.\.HEAD" -- (.*?); then needed=false',
                           webtests, re.S).group(1).replace("\\\n", " ").split()
        self.assertEqual(needed, self.PR_WEB_PATHS)
        for path in needed:
            self.assertTrue((ROOT / path).exists(), path)
        # fails open: true unless a pull request's diff misses every path, in one place
        run = [l.strip() for l in webtests.split("run: |\n", 1)[1].split("\n        env:", 1)[0].splitlines()]
        self.assertEqual(run[0], "needed=true")
        self.assertTrue(run[1].startswith('if [ "$EVENT" = pull_request ] && git diff --quiet'), run[1])
        self.assertEqual(sum(l.count("needed=false") for l in run), 1)
        # one switch for the whole job: when it runs, the core set runs (no Playwright-less half on macOS)
        self.assertNotIn("playwright", changes.split("\n    steps:", 1)[0])
        self.assertNotIn("needs.changes.outputs.playwright", self.job("web"))
        self.assertNotIn("cargo build -q -p nunchiro", self.job("web"))

    def test_the_page_free_specs_run_on_linux_on_every_run(self):
        step = next(s for s in self.steps(self.job("lint")) if s.startswith("name: Page-free web specs"))
        self.assertIn("run: .github/scripts/web-core.sh --config ../.github/scripts/page-free.config.ts\n", step)
        self.assertIn("WEB_CORE_LIST: .github/scripts/page-free.txt", step)
        self.assertNotIn("if:", step)
        self.assertRegex(self.job("lint"), r"^    runs-on: ubuntu-latest\n")
        config = (ROOT / ".github/scripts/page-free.config.ts").read_text()
        for absent in (r"\bglobalSetup\b", r"\bwebServer\b", r"^\s*import\b"):
            self.assertNotRegex(config, re.compile(absent, re.M))
        core = (ROOT / "web/tests/core-set.txt").read_text().splitlines()
        listed = [l for l in (ROOT / ".github/scripts/page-free.txt").read_text().splitlines() if l and not l.startswith("#")]
        self.assertTrue(listed)
        for line in listed:
            # a part of the gate's core set, which still runs it whole on macOS
            self.assertIn(line, core)
            spec = (ROOT / "web/tests" / line.split(" | ")[0]).read_text()
            # no page and no core: Playwright's own `test`, never the fixtures that start a core or open a window
            self.assertRegex(spec, r"import \{[^}]*\btest\b[^}]*\} from '@playwright/test'", line)
            self.assertNotRegex(spec, r"from '\./(fixtures|agent-pane|acp-fakes)'", line)
            self.assertNotRegex(spec, r"\{[^}]*\b(page|context|browser|request)\b[^}]*\}\s*\)\s*=>", line)

    def test_a_queue_job_first_checks_that_its_entry_still_exists(self):
        firsts = {name: self.steps(self.job(name))[0] for name in ("rust-build", "rust-test", "app", "web")}
        for name, first in firsts.items():
            self.assertTrue(first.startswith("name: Stop when this queue entry is gone"), name)
            self.assertEqual(first, firsts["rust-build"], f"{name}: the four copies are identical")
        first = firsts["rust-build"]
        self.assertIn("if: github.event_name == 'merge_group'", first)
        # git bounds a silent server itself (exit 128) and its helper ends with it; an alarm around git left it running
        self.assertIn("git -c http.lowSpeedLimit=1 -c http.lowSpeedTime=30 ls-remote --exit-code "
                      '"$GITHUB_SERVER_URL/$GITHUB_REPOSITORY" "$GITHUB_REF"', first)
        self.assertNotIn("alarm", first)
        # only "no such ref" (2), seen on both tries, stops the job; any other result goes on
        self.assertIn('[ "$rc" = 2 ] || break', first)
        self.assertIn('if [ "$gone" = 2 ]; then', first)

    def test_the_queue_checks_the_message_that_lands(self):
        # without a restart at auto-merge, a title or body edited after the pull-request run lands as the squash message
        step = next(s for s in self.steps(self.job("lint")) if s.startswith("name: Landing commit message"))
        self.assertIn("if: github.event_name == 'merge_group'\n", step)
        self.assertIn('git log -1 --format=%B > "$RUNNER_TEMP/landing-message"', step)
        self.assertIn('scripts/check-messages.sh "$RUNNER_TEMP/landing-message"', step)

    # The QUEUE_MAC_JOBS switch: the two merge-queue jobs a self-hosted MacBook may take, each with the step list of its
    # GitHub-hosted twin (a YAML alias).
    MAC = {"rust-build-mac": ("build", "rust-build", "rust_build_steps"), "web-mac": ("web", "web", "web_steps")}
    GATE_NEEDS = ["lint", "changes", "route", "watch-build", "watch-web", "rust-build", "rust-test", "app", "web",
                  "runner-1", "rust-build-2", "rust-test-2", "app-2", "web-2",
                  "runner-2", "rust-build-3", "rust-test-3", "app-3", "web-3"]
    # The macOS jobs with copies for a job that got no runner: the judge's output name and the shared step list.
    RETRY = {"rust-build": ("build", "rust_build_steps"), "rust-test": ("test", "rust_test_steps"),
             "app": ("app", "app_steps"), "web": ("web", "web_steps")}
    # Where a try runs. The original is on arm64 (what the product ships). Its first copy is on Intel: when GitHub has
    # no arm64 runner, the Intel pool had one in 11 seconds (run 46718748941). The second copy is on arm64 again.
    ARM, INTEL = "macos-latest", "macos-15-intel"
    TRY_RUNNER = {"": ARM, "-2": INTEL, "-3": ARM}
    # The build copies' conditions: an Intel test copy needs an Intel build, also when the arm64 build had passed; the
    # arm64 build of the third try runs only when the run has no arm64 archive (the first build got no runner).
    BUILD_COPY = {2: "(needs.runner-1.outputs.build == 'true' || needs.runner-1.outputs.test == 'true')",
                  3: "needs.runner-1.outputs.build == 'true'"
                     " && (needs.runner-2.outputs.build == 'true' || needs.runner-2.outputs.test == 'true')"}
    TEST_COPY = {2: "needs.rust-build-2.result == 'success'",
                 3: "(needs.rust-build-3.result == 'success' || needs.rust-build-3.result == 'skipped')"}

    def test_a_macos_job_that_got_no_runner_runs_again_at_most_twice(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^  ([a-z0-9-]+):\n", ci.split("\njobs:\n", 1)[1], re.M)
        needs = {name: "".join(re.findall(r"^    needs: (.*)$", self.job(name), re.M)) for name in names}
        for base, (slot, steps) in self.RETRY.items():
            self.assertIn(f"\n    steps: &{steps}\n", self.job(base))
            self.assertNotIn(f"{base}-4", names, "two more tries, no third")
            for n, judge in ((2, "runner-1"), (3, "runner-2")):
                copy = self.job(f"{base}-{n}")
                # the same steps, only when its judge saw the try before get no runner
                self.assertIn(f"\n    steps: *{steps}\n", copy)
                self.assertIn(f"\n    runs-on: {self.TRY_RUNNER[f'-{n}']}\n", copy)
                want = self.BUILD_COPY[n] if base == "rust-build" else f"needs.{judge}.outputs.{slot} == 'true'"
                self.assertTrue(self.cond(copy).startswith(f"${{{{ !cancelled() && {want}"), self.cond(copy))
                self.assertIn(judge, needs[f"{base}-{n}"])
        # the tests of a copied build run after that copy; a copy's partitions are the judge's list, of the same two;
        # on a push after the queue's pass (`queued`) no copy repeats the tests, as the original does not
        for n, judge in ((2, "runner-1"), (3, "runner-2")):
            self.assertEqual(self.cond(self.job(f"rust-build-{n}")), f"${{{{ !cancelled() && {self.BUILD_COPY[n]} }}}}")
            self.assertEqual(self.cond(self.job(f"rust-test-{n}")),
                             f"${{{{ !cancelled() && needs.{judge}.outputs.test == 'true' && needs.changes.outputs.queued != 'true'"
                             f" && {self.TEST_COPY[n]} }}}}")
            self.assertIn("changes", needs[f"rust-test-{n}"])
            # a condition on a job's result reads nothing unless that job is needed
            self.assertIn(f"rust-build-{n}", needs[f"rust-test-{n}"])
            self.assertIn(f"partition: ${{{{ fromJSON(needs.{judge}.outputs.parts || '[1]') }}}}\n", self.job(f"rust-test-{n}"))
        self.assertRegex(self.job("rust-test"), r"\n        partition: \[1, 2\](?: #.*)?\n")
        self.assertIn("--partition count:${{ matrix.partition }}/2\n", self.job("rust-test"))
        # each judge waits for every job it judges, and runs only when one of them was cancelled or abandoned: a job that
        # got no runner reads `abandoned` in `needs` (the gate logs of the runs in REAL_NEEDS), `cancelled` in the REST API
        self.assertEqual(needs["runner-1"], "[lint, changes, rust-build, rust-test, app, web]")
        self.assertEqual(needs["runner-2"], "[runner-1, rust-build-2, rust-test-2, app-2, web-2]")
        ended = "(contains(needs.*.result, 'abandoned') || contains(needs.*.result, 'cancelled'))"
        self.assertEqual(self.cond(self.job("runner-1")), f"${{{{ !cancelled() && {ended} }}}}")
        self.assertEqual(self.cond(self.job("runner-2")),
                         f"${{{{ !cancelled() && needs.runner-1.outputs.any == 'true' && {ended} }}}}")
        # the cache check of a push counts an arm64 copy's build as the build (`rust-build-3` saved the cache as well);
        # an Intel copy (`-2`) saves no cache, so its pass leaves main's arm64 caches to the next push
        queued = next(s for s in self.steps(self.job("changes")) if s.startswith("id: queued"))
        self.assertIn("""--jq '[.jobs[] | select(.conclusion == "success") | .name | sub("-3$"; "")"""
                      """ | select(. == "rust-build" or . == "app")] | unique | length'""", queued)
        self.assertIn('if [ "$built" = 2 ]; then warm=true; break; fi', queued)
        for judge, suffix in (("runner-1", "''"), ("runner-2", "-2")):
            job = self.job(judge)
            self.assertIn(f"\n        run: .github/scripts/no-runner.sh {suffix}\n", job)
            self.assertIn("\n    runs-on: ubuntu-latest\n", job)
            # reads only: the job list and its annotations; never a write, so it cannot re-run, approve or dispatch
            self.assertEqual(re.search(r"\n    permissions:\n((?:      .*\n)+)", job).group(1).split("\n")[:3],
                             ["      contents: read", "      actions: read # this run's jobs",
                              "      checks: read # their annotations (the job's id is its check run's)"])

    # The Intel copies' time limits. Measured cold on macos-15-intel (4 CPUs, no cache; run 46720534475): rust-build
    # 14 minutes, a rust-test partition 14, app 19, web 14. So 45 is 2.4 times the slowest, and the Intel build needs
    # less than the arm64 build's 75.
    INTEL_LIMIT = {"rust-build": 45, "rust-test": 45, "app": 45, "web": 45}

    def test_the_first_copy_runs_on_intel_and_the_second_on_arm64_again(self):
        for base in self.RETRY:
            for suffix, runner in self.TRY_RUNNER.items():
                (runs_on,) = re.findall(r"^    runs-on: (.*)$", self.job(base + suffix), re.M)
                self.assertEqual(runs_on, runner, base + suffix)
        limit = {base + suffix: int(re.search(r"^    timeout-minutes: (\d+)$", self.job(base + suffix), re.M).group(1))
                 for base in self.RETRY for suffix in self.TRY_RUNNER}
        # the arm64 tries keep their limits; the Intel runner is slower and starts with no cache
        for base, minutes in {"rust-build": 75, "rust-test": 45, "app": 45, "web": 45}.items():
            self.assertEqual((limit[base], limit[base + "-3"]), (minutes, minutes), base)
        self.assertEqual({base: limit[base + "-2"] for base in self.RETRY}, self.INTEL_LIMIT)
        # The longest chain must end inside the queue's check_response_timeout_minutes (360): the build gets no runner,
        # the Intel build and tests run to their limits and one Intel partition gets no runner, then the arm64 build and
        # that partition run to theirs. Five macOS jobs each wait the 15 minutes after which GitHub now gives a job up
        # (run 46709933213), and the two judges and `gate` may take 5 each. Before the first build: `changes` beside
        # `route`, then the MacBook's watcher to its limit (the switch on). 335 minutes in all.
        def minutes(name):
            return int(re.search(r"^    timeout-minutes: (\d+)$", self.job(name), re.M).group(1))
        before = max(minutes("changes"), minutes("route")) + minutes("watch-build")
        longest = (before + 5 * 15 + limit["rust-build-2"] + limit["rust-test-2"] + limit["rust-build-3"] + limit["rust-test-3"]
                   + minutes("runner-1") + minutes("runner-2") + minutes("gate"))
        self.assertEqual(longest, 335)
        self.assertLessEqual(longest, 360)

    def test_an_intel_test_copy_never_runs_an_arm64_build_s_archive(self):
        # one archive name per architecture: an Intel job uploads and downloads `-x64`, an arm64 job never does
        self.assertIn("name: nextest-archive${{ runner.environment == 'self-hosted' && '-mac' || runner.arch == 'X64' && '-x64' || '' }}\n",
                      self.job("rust-build"))
        self.assertIn("name: nextest-archive${{ runner.arch == 'X64' && '-x64' || needs.watch-build.outputs.result == 'ok' && '-mac' || '' }}\n",
                      self.job("rust-test"))
        # so the Intel tests need the Intel build in the same run: it runs for a test partition that got no runner too
        # (the arm64 build had passed then), and its tests never start without it
        self.assertEqual(self.cond(self.job("rust-build-2")),
                         "${{ !cancelled() && (needs.runner-1.outputs.build == 'true' || needs.runner-1.outputs.test == 'true') }}")
        self.assertTrue(self.cond(self.job("rust-test-2")).endswith("&& needs.rust-build-2.result == 'success' }}"))
        # the third try is arm64: its tests take the first build's archive when there is one, and `rust-build-3`
        # builds one only when there is none (it would upload the same name twice otherwise)
        self.assertEqual(self.cond(self.job("rust-build-3")),
                         "${{ !cancelled() && needs.runner-1.outputs.build == 'true'"
                         " && (needs.runner-2.outputs.build == 'true' || needs.runner-2.outputs.test == 'true') }}")
        self.assertEqual(re.search(r"^    needs: (.*)$", self.job("rust-build-3"), re.M).group(1), "[route, runner-1, runner-2]")

    # Swatinem/rust-cache v2.9.3: its key holds os.arch() (src/config.ts: `key += -${runnerOS}-${runnerArch}`), so an
    # Intel job's restore finds no arm64 cache. Before changing this pin, read the new version's key.
    RUST_CACHE = "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0"
    MAC_ACTIONS = {"actions/checkout", "Swatinem/rust-cache", "taiki-e/install-action", "pnpm/action-setup",
                   "actions/setup-node", "actions/upload-artifact", "actions/download-artifact", "actions/cache"}

    def test_an_intel_job_restores_no_arm64_cache_and_saves_none(self):
        seen = set()
        for base in self.RETRY:
            for step in self.steps(self.job(base)):
                used = re.search(r"^\s*uses: (([^@\s]+)@\S+)", step, re.M)
                if not used:
                    continue
                pinned, action = used.groups()
                seen.add(action)
                # a new action in a macOS step list: does it read or save a cache, and under which key?
                self.assertIn(action, self.MAC_ACTIONS, base)
                if action == "Swatinem/rust-cache":
                    self.assertEqual(pinned, self.RUST_CACHE, base)
                    self.assertIn(re.search(r"^\s*save-if: (.*)$", step, re.M).group(1),
                                  ("false", "${{ github.ref == 'refs/heads/main' && runner.arch == 'ARM64' }}"), base)
                if action == "actions/setup-node":
                    # the pnpm store: an Intel job has no cache of it on main, so it would save one on every run
                    self.assertIn("\n          cache: ${{ runner.arch == 'ARM64' && 'pnpm' || '' }}\n", step + "\n", base)
                if action == "actions/cache":
                    # Playwright's browsers: this key holds no architecture, and an arm64 browser does not start on Intel
                    self.assertIn("\n        if: runner.arch == 'ARM64'\n", step, base)
        self.assertLessEqual({"Swatinem/rust-cache", "actions/setup-node", "actions/cache"}, seen)

    def test_the_gate_says_which_runner_ran_each_try(self):
        # run 46709933213: the arm64 build passed, both test partitions got no runner after 15 minutes
        real = json.loads(self.REAL_NEEDS[46709933213])
        needs = {name: real.get(name, {"result": "skipped", "outputs": {}}) for name in self.GATE_NEEDS}
        flags = {"build": "false", "test": "true", "parts": "[1, 2]", "app": "false", "web": "false", "any": "true"}
        intel = {**needs, "runner-1": {"result": "success", "outputs": flags},
                 "rust-build-2": {"result": "success", "outputs": {}}, "rust-test-2": {"result": "success", "outputs": {}}}
        # the Intel copy passed: green, and the run says where each try ran
        r = self.gate_step(intel, "merge_group")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn("rust-test: rust-test abandoned on macos-latest (arm64) -> rust-test-2 success on macos-15-intel (x86_64)\n", r.stdout)
        self.assertIn("rust-build: rust-build success on macos-latest (arm64) -> rust-build-2 success on macos-15-intel (x86_64)\n", r.stdout)
        self.assertIn("web: web success on macos-latest (arm64)\n", r.stdout)
        self.assertIn("app: skipped\n", r.stdout)
        # the Intel copy failed for real: red (the second judge names nothing after a real failure, or does not run)
        none = {**flags, "test": "false", "parts": "[]", "any": "false"}
        for second in ({}, {"runner-2": {"result": "success", "outputs": none}}):
            r = self.gate_step({**intel, "rust-test-2": {"result": "failure", "outputs": {}}, **second}, "merge_group")
            self.assertEqual(r.returncode, 1, r.stdout)
            self.assertIn("-> rust-test-2 failure on macos-15-intel (x86_64)\n", r.stdout)
        # an Intel build that failed for real left its tests skipped: red
        r = self.gate_step({**intel, "rust-build-2": {"result": "failure", "outputs": {}},
                            "rust-test-2": {"result": "skipped", "outputs": {}}}, "merge_group")
        self.assertEqual(r.returncode, 1, r.stdout)
        # the Intel copy got no runner either and the arm64 copy passed: green through the third try
        r = self.gate_step({**intel, "rust-test-2": {"result": "abandoned", "outputs": {}},
                            "runner-2": {"result": "success", "outputs": flags},
                            "rust-test-3": {"result": "success", "outputs": {}}}, "merge_group")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn("rust-test: rust-test abandoned on macos-latest (arm64) -> rust-test-2 abandoned on macos-15-intel (x86_64)"
                      " -> rust-test-3 success on macos-latest (arm64)\n", r.stdout)
        # the names in those lines are the runners the jobs have
        for line in r.stdout.splitlines():
            for name, runner in re.findall(r"([a-z-]+(?:-[23])?) \w+ on (\S+) \(", line):
                self.assertIn(f"\n    runs-on: {runner}\n", self.job(name), line)

    @staticmethod
    def cond(job):
        """A job's `if`, on one line."""
        return " ".join(re.search(r"\n    if: (?:>-\n)?(.*(?:\n      .*)*)", "\n" + job).group(1).split())

    def test_the_switch_changes_only_what_it_must_in_the_hosted_jobs(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        # the conditions from before the switch, between the two new terms
        build = ("needs.changes.outputs.ready == 'true' && needs.changes.outputs.docs_only != 'true'"
                 " && needs.changes.outputs.web_only != 'true' && needs.changes.outputs.tested != 'true'")
        web = ("(needs.changes.outputs.ready == 'true' || needs.changes.outputs.web == 'true')"
               " && needs.changes.outputs.docs_only != 'true' && needs.changes.outputs.web_repeat != 'true'")
        self.assertEqual(self.cond(self.job("rust-build")), f"!cancelled() && {build} && needs.watch-build.outputs.result != 'ok'")
        self.assertEqual(self.cond(self.job("web")), f"!cancelled() && {web} && needs.watch-web.outputs.result != 'ok'")
        # unset or `off`: no routing job, so no MacBook job and no watcher
        self.assertEqual(self.cond(self.job("route")),
                         "github.event_name == 'merge_group' && vars.QUEUE_MAC_JOBS != '' && vars.QUEUE_MAC_JOBS != 'off'")
        # every job, the MacBook's included, has a read-only token unless it asks for more; only reads are asked for
        self.assertIn("\npermissions:\n  contents: read\n\n", ci)
        self.assertEqual(set(re.findall(r"^      [a-z-]+: (\w+)(?: #.*)?$", "".join(
            re.findall(r"^    permissions:\n((?:      .*\n)+)", ci, re.M)), re.M)), {"read"})
        # a main tip is the commit of its queue run, which a waiting MacBook job keeps open: not one group, or main waits
        self.assertIn("\nconcurrency:\n  group: ci-${{ github.event.pull_request.number || format('{0}-{1}', github.event_name,"
                      " github.sha) }}\n  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n", ci)

    def test_a_watcher_gives_up_before_its_own_time_limit(self):
        for slot, (job, minutes) in {"build": ("rust-build-mac", 25), "web": ("web-mac", 30)}.items():
            watcher = self.job(f"watch-{slot}")
            pickup, cap = re.search(rf"\n        run: \.github/scripts/mac-watch\.sh {job} (\d+) (\d+)\n", watcher).groups()
            limit = int(re.search(r"^    timeout-minutes: (\d+)$", watcher, re.M).group(1))
            # stopped by its limit it would write nothing; one more read and a slow start must fit below it
            self.assertLessEqual(int(cap) + 120, limit * 60, slot)
            self.assertEqual(int(cap), minutes * 60, slot)
            self.assertIn(f"\n    timeout-minutes: {minutes}\n", self.job(job))
            # the MacBook job stops itself (150 s) before its watcher starts the hosted job (180 s)
            self.assertEqual(pickup, "180", slot)
            self.assertIn("-le 150 ]", self.steps(self.job(self.MAC[job][1]))[1])

    def test_only_the_two_merge_queue_twins_run_on_the_macbook(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^  ([a-z0-9-]+):\n", ci.split("\njobs:\n", 1)[1], re.M)
        self.assertLessEqual(set(self.MAC) | set(self.GATE_NEEDS), set(names))
        for name in names:
            job = self.job(name)
            (runs_on,) = re.findall(r"^    runs-on: (.*)$", job, re.M)
            # a fixed runner, never an expression: no event, fork or variable can turn another job to the MacBook
            if name not in self.MAC:
                first_copy = name in {base + "-2" for base in self.RETRY}
                self.assertIn(runs_on, ("ubuntu-latest", self.INTEL if first_copy else self.ARM), name)
                continue
            slot, twin, steps = self.MAC[name]
            self.assertEqual(runs_on, f"[self-hosted, macOS, ARM64, nunchiro-queue-mac, nunchiro-queue-mac-{slot}]")
            cond = self.cond(job)
            self.assertTrue(cond.startswith(f"github.event_name == 'merge_group' && needs.route.outputs.{slot} == 'true'"), cond)
            self.assertNotIn("||", cond, "every term must hold")
            self.assertTrue(job.startswith("    needs: [changes, route]\n"), name)
            # its failure only sends the job to macos-latest; it must not colour the run
            self.assertIn("\n    continue-on-error: true", job)
            self.assertIn(f"\n    steps: *{steps}\n", job)
            self.assertIn(f"\n    steps: &{steps}\n", self.job(twin))
            self.assertEqual(self.job(twin).count("runs-on: macos-latest"), 1, twin)
            # the watcher runs exactly when the MacBook job does
            self.assertEqual(self.cond(self.job(f"watch-{slot}")), cond)
        for other in (ROOT / ".github/workflows").glob("*.yml"):
            if other.name != "ci.yml":
                self.assertNotIn("self-hosted", "".join(re.findall(r"runs-on:.*", other.read_text())), other.name)

    def test_the_macbook_only_steps_frame_each_shared_list(self):
        for name in ("rust-build", "web"):
            steps = self.steps(self.job(name))
            self.assertTrue(steps[0].startswith("name: Stop when this queue entry is gone"), name)
            self.assertTrue(steps[1].startswith("name: Still wanted"), name)
            self.assertIn("run: '[ $(( $(date +%s) - DECIDED_AT )) -le 150 ]'", steps[1])
            self.assertIn("DECIDED_AT: ${{ needs.route.outputs.decided_at }}", steps[1])
            self.assertTrue(steps[2].startswith("uses: actions/checkout@"), "no work before the check")
            self.assertTrue(steps[-1].startswith("name: mac-done"), "the watcher reads the last step by this name")
            for step in (steps[1], steps[-1]):
                self.assertIn("\n        if: runner.environment == 'self-hosted'\n", step)
        # two artifact names: a late MacBook job and its hosted twin never collide, and the tests take the one that counts
        self.assertIn("name: nextest-archive${{ runner.environment == 'self-hosted' && '-mac' ||", self.job("rust-build"))
        self.assertIn("|| needs.watch-build.outputs.result == 'ok' && '-mac' || '' }}\n", self.job("rust-test"))

    def test_the_gate_never_waits_for_the_macbook(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^  ([a-z0-9-]+):\n", ci.split("\njobs:\n", 1)[1], re.M)
        needs = {name: "".join(re.findall(r"^    needs: (.*)$", self.job(name), re.M)) for name in names}
        self.assertEqual(needs["gate"], "[%s]" % ", ".join(self.GATE_NEEDS))
        # a job the MacBook does not pick up stays queued for 24 hours: nothing may need one, so nothing the gate needs can
        for name, listed in needs.items():
            self.assertNotRegex(listed, r"-mac\b", name)
        self.assertIn("&& needs.watch-build.outputs.result != 'ok'", self.cond(self.job("rust-build")))
        self.assertIn("&& needs.watch-web.outputs.result != 'ok'", self.cond(self.job("web")))
        self.assertEqual(self.cond(self.job("rust-test")),
                         "${{ !cancelled() && needs.changes.outputs.queued != 'true'"
                         " && (needs.rust-build.result == 'success' || needs.watch-build.outputs.result == 'ok') }}")

    def test_main_runs_only_the_jobs_that_save_a_cache_after_its_queue_run_passed(self):
        changes = self.job("changes")
        for out in ("tested", "queued", "web_repeat"):
            self.assertIn(f"\n      {out}: ${{{{ steps.queued.outputs.{out} }}}}\n", changes)
        queued = next(s for s in self.steps(changes) if s.startswith("id: queued"))
        self.assertIn("if: github.event_name == 'push'\n", queued)
        # `queued`: the queue's gate passed for this very commit; `web_repeat`: that, and no Playwright version change
        self.assertIn('echo "queued=$ok" >> "$GITHUB_OUTPUT"', queued)
        self.assertIn("web_repeat=false\n", queued)
        self.assertIn('if [ "$ok" = true ] && git diff --quiet "$BEFORE" "$SHA" -- \'*pnpm-lock.yaml\'; then web_repeat=true; fi',
                      queued)
        self.assertIn('echo "web_repeat=$web_repeat" >> "$GITHUB_OUTPUT"', queued)
        # the jobs that save main's caches keep their rule: they run unless `tested` (keys unchanged and caches built)
        for name in ("rust-build", "app"):
            self.assertIn("needs.changes.outputs.tested != 'true'", self.cond(self.job(name)), name)
            self.assertNotIn("queued", self.cond(self.job(name)), name)
        self.assertIn("save-if: ${{ github.ref == 'refs/heads/main' && runner.arch == 'ARM64' }}", self.job("rust-build"))
        self.assertIn("save-if: ${{ github.ref == 'refs/heads/main' && runner.arch == 'ARM64' }}", self.job("app"))
        self.assertIn("changes", re.search(r"^    needs: (.*)$", self.job("rust-test"), re.M).group(1))
        # on a push: the tests may be skipped after the queue's pass, web only when it also saves no browsers
        push = {"route": "skipped", "watch-build": "skipped", "watch-web": "skipped"}
        self.assertTrue(self.gate({**push, "rust-test": "skipped", "web": "skipped"}, event="push", tested="false",
                                  queued="true", web_repeat="true"))
        self.assertFalse(self.gate({**push, "web": "skipped"}, event="push", tested="false", queued="true", web_repeat="false"))
        self.assertTrue(self.gate({**push, "rust-test": "skipped"}, event="push", tested="false", queued="true", web_repeat="false"))
        for job in ("rust-build", "app"):
            self.assertFalse(self.gate({**push, job: "skipped"}, event="push", tested="false", queued="true", web_repeat="true"), job)
        # a commit the queue did not pass (a bypass), and any other event: every job as before
        self.assertFalse(self.gate({**push, "rust-test": "skipped"}, event="push", queued="false", web_repeat="false"))
        for event in ("merge_group", "pull_request"):
            self.assertFalse(self.gate({**push, "rust-test": "skipped"}, event=event, queued="true", web_repeat="true"), event)
            self.assertFalse(self.gate({**push, "web": "skipped"}, event=event, queued="true", web_repeat="true"), event)

    def gate_step(self, needs, event):
        """The gate step's own script over a whole `needs` context: exit 0 when the gate passes, and what it printed."""
        script = "\n".join(l[10:] for l in self.job("gate").split("        run: |\n", 1)[1].splitlines())
        r = subprocess.run(["bash", "-eo", "pipefail", "-c", script], capture_output=True, text=True, timeout=30,
                           env={"PATH": os.environ["PATH"], "RESULTS": json.dumps(needs), "EVENT": event})
        self.assertIn(r.returncode, (0, 1), r.stderr)
        return r

    def run_gate(self, needs, event):
        """True when the gate passes."""
        return self.gate_step(needs, event).returncode == 0

    # The `needs` that gate logged in merge-queue runs that a missing runner failed (gh run view --log of the gate job),
    # as logged. A job that got no runner reads `abandoned`; in 46454093560 rust-test's partition 1 failed after 10
    # steps and partition 2 got no runner, and the matrix's result is `abandoned` all the same. In 46709933213 GitHub
    # gave both partitions up after 15 minutes, not 45.
    REAL_NEEDS = {
        46709933213: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"false","docs_only":"false","web_only":"false","web":"true","playwright":"true","ready":"true"}},"route":{"result":"skipped","outputs":{}},"watch-build":{"result":"skipped","outputs":{}},"watch-web":{"result":"skipped","outputs":{}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46624122153: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"web":"true","ready":"true","app":"false","docs_only":"false","web_only":"false"}},"rust-build":{"result":"abandoned","outputs":{}},"rust-test":{"result":"skipped","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46618481228: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"false","docs_only":"false","web_only":"false","web":"true","ready":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46508749542: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"true","docs_only":"false","web_only":"false","web":"true","ready":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"abandoned","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46490752404: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"false","docs_only":"false","web_only":"false","web":"true","ready":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"abandoned","outputs":{}}}',
        46487561701: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"false","docs_only":"false","web_only":"false","web":"true","ready":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46481422165: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"true","docs_only":"false","web_only":"false","web":"true","ready":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"success","outputs":{}},"web":{"result":"success","outputs":{}}}',
        46454093560: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"ready":"true","app":"true","docs_only":"false","web_only":"false","web":"true"}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"abandoned","outputs":{}},"web":{"result":"success","outputs":{}}}',
    }

    def test_the_gate_repairs_the_real_runs_that_a_missing_runner_failed(self):
        slot = {name: s for name, (s, _) in self.RETRY.items()}
        for run, logged in self.REAL_NEEDS.items():
            real = json.loads(logged)
            # the jobs that did not exist then: skipped, as when no judge runs
            needs = {name: real.get(name, {"result": "skipped", "outputs": {}}) for name in self.GATE_NEEDS}
            self.assertFalse(self.run_gate(needs, "merge_group"), f"{run}: red without a judge, as it was")
            gone = [name for name, n in real.items() if n["result"] == "abandoned"]
            flags = {s: "false" for s in slot.values()}
            for name in gone:
                flags[slot[name]] = "true"
                if name == "rust-build":
                    flags["test"] = "true"
            judged = {**needs, "runner-1": {"result": "success", "outputs": flags}}
            for name in gone + (["rust-test"] if "rust-build" in gone else []):
                judged[f"{name}-2"] = {"result": "success", "outputs": {}}
            if run == 46454093560:
                # partition 1 failed: the judge names nothing (test_ci_no_runner.py, this run's jobs), and gate stays red
                self.assertFalse(self.run_gate({**needs, "runner-1": {"result": "success", "outputs": {
                    s: "false" for s in slot.values()}}}, "merge_group"), run)
                continue
            self.assertTrue(self.run_gate(judged, "merge_group"), f"{run}: green through its copies")
            for name in gone:
                self.assertFalse(self.run_gate({**judged, f"{name}-2": {"result": "abandoned", "outputs": {}}}, "merge_group"),
                                 f"{run}: {name}-2 abandoned and no third try")

    def gate(self, results=(), event="merge_group", **changes):
        """The gate step's own script over a `needs` context: every job passed, but for `results` (a job's result, or
        a watcher's result and output) and `changes` (outputs of the `changes` job). True when the gate passes."""
        needs = {name: {"result": "success", "outputs": {}} for name in self.GATE_NEEDS}
        needs["changes"]["outputs"] = {"app": "true", "docs_only": "false", "web_only": "false", "web": "true",
                                       "ready": "true", "tested": "", **changes}
        for name, result in dict(results).items():
            result, output = result if isinstance(result, tuple) else (result, None)
            needs[name] = {"result": result, "outputs": output if isinstance(output, dict) else {"result": output} if output else {}}
        return self.run_gate(needs, event)

    def test_the_gate_takes_a_macbook_result_only_from_its_watcher(self):
        off = {"route": "skipped", "watch-build": "skipped", "watch-web": "skipped"}
        ok, fallback = ("success", "ok"), ("success", "fallback")
        # the switch off: as before
        self.assertTrue(self.gate(off))
        self.assertTrue(self.gate(off, event="push"))
        self.assertTrue(self.gate({**off, "rust-build": "skipped", "rust-test": "skipped", "app": "skipped"},
                                  event="pull_request", ready="false"))
        self.assertTrue(self.gate({**off, "rust-build": "skipped", "rust-test": "skipped", "web": "skipped"}, docs_only="true"))
        for job in ("lint", "changes", "rust-build", "rust-test", "app", "web"):
            for result in ("failure", "cancelled", "skipped"):
                self.assertFalse(self.gate({**off, job: result}), f"{job} {result}")
        # the three jobs that only choose a runner pass with any result: the hosted job then ran and is judged
        for result in ("failure", "cancelled", "skipped"):
            self.assertTrue(self.gate({**off, "route": result}), result)
            self.assertTrue(self.gate({"watch-build": result, "watch-web": result}), result)
            self.assertFalse(self.gate({"watch-build": result, "rust-build": "skipped"}), result)
            self.assertFalse(self.gate({"watch-web": result, "web": "skipped"}), result)
        # the MacBook built or tested it: only its own hosted twin may be skipped, and only on the watcher's `ok`
        self.assertTrue(self.gate({"watch-build": ok, "rust-build": "skipped", "watch-web": fallback}))
        self.assertTrue(self.gate({"watch-web": ok, "web": "skipped", "watch-build": fallback}))
        self.assertTrue(self.gate({"watch-build": ok, "rust-build": "skipped", "watch-web": ok, "web": "skipped"}))
        self.assertFalse(self.gate({"watch-build": fallback, "rust-build": "skipped", "watch-web": ok}))
        self.assertFalse(self.gate({"watch-web": fallback, "web": "skipped", "watch-build": ok}))
        self.assertFalse(self.gate({"watch-build": ok, "watch-web": ok, "app": "skipped"}))
        # a hosted failure after a fallback is red, and the tests of a MacBook build must still pass
        self.assertFalse(self.gate({"watch-build": fallback, "rust-build": "failure", "rust-test": "skipped"}))
        self.assertFalse(self.gate({"watch-web": fallback, "web": "failure"}))
        for result in ("failure", "cancelled", "skipped"):
            self.assertFalse(self.gate({"watch-build": ok, "rust-build": "skipped", "rust-test": result}), result)

    def test_the_gate_passes_a_job_that_got_no_runner_only_on_its_green_copy(self):
        def judged(**flags):
            return ("success", {"build": "false", "app": "false", "web": "false", "test": "false", **flags})
        for base, (slot, _) in self.RETRY.items():
            # what `needs` says of a job that got no runner (abandoned), and what a cancel says
            for gone in ("abandoned", "cancelled"):
                self.assertTrue(self.gate({base: gone, "runner-1": judged(**{slot: "true"})}), f"{base} {gone}")
                self.assertFalse(self.gate({base: gone}), f"{base} {gone} without a judge")
            first = {base: "cancelled", "runner-1": judged(**{slot: "true"})}
            self.assertTrue(self.gate(first), base)
            # the copy must pass: failed, cancelled or skipped is red
            for result in ("failure", "cancelled", "skipped"):
                self.assertFalse(self.gate({**first, f"{base}-2": result}), f"{base}-2 {result}")
            # the third try, only when the second judge also saw no runner
            second = {**first, f"{base}-2": "cancelled", "runner-2": judged(**{slot: "true"})}
            self.assertTrue(self.gate(second), base)
            self.assertFalse(self.gate({**second, "runner-2": judged()}), base)
            for result in ("failure", "cancelled", "skipped"):
                self.assertFalse(self.gate({**second, f"{base}-3": result}), f"{base}-3 {result}")
            # without the judge's word for this very job, a cancel is red as before
            self.assertFalse(self.gate({base: "cancelled"}), base)
            self.assertFalse(self.gate({base: "cancelled", "runner-1": judged()}), base)
            other = next(s for s, _ in self.RETRY.values() if s != slot)
            self.assertFalse(self.gate({base: "cancelled", "runner-1": judged(**{other: "true"})}), base)
            # a job that failed (it ran steps) is red whatever a judge wrote: only a cancel can stand for no runner
            self.assertFalse(self.gate({base: "failure", "runner-1": judged(**{slot: "true"})}), base)
        # a build that got no runner skipped its tests; both pass only through their copies
        both = {"rust-build": "cancelled", "rust-test": "skipped", "runner-1": judged(build="true", test="true")}
        self.assertTrue(self.gate(both))
        self.assertFalse(self.gate({**both, "rust-test-2": "skipped"}))
        self.assertFalse(self.gate({**both, "runner-1": judged(build="true")}))
        # the judges and the copies pass with any result: they are judged through the job they stand in for
        for result in ("failure", "cancelled", "skipped"):
            self.assertTrue(self.gate({name: result for name in self.GATE_NEEDS if name.startswith("runner-")
                                       or name[-2:] in ("-2", "-3")}), result)


class Ratchets(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="ci-ratchets-"))
        self.addCleanup(shutil.rmtree, self.dir)
        for rel in COPY:
            (self.dir / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / rel, self.dir / rel)
        self.git("init", "-q")
        self.git("config", "user.email", "t@localhost")
        self.git("config", "user.name", "t")
        # main is already over its baselines: a.css has 2 hex (baseline 1), big.rs 2,600 lines (baseline 2,500)
        self.put("web/src/a.css", "a { color: #fff; background: #000; }\n")
        self.put("src/big.rs", "x\n" * 2600)
        self.put("src/mid.rs", "x\n" * 1700)  # listed under the limit, also over its number
        self.put("scripts/raw-literals.baseline", "hex a.css 1\n")
        self.put("scripts/file-sizes.baseline", "# header\n2500 src/big.rs\n1500 src/mid.rs\n")
        self.put("scripts/dead-click.baseline", "s|div.a|A\n")
        self.commit("base")
        self.git("tag", "base")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.dir, check=True, capture_output=True, text=True).stdout

    def put(self, rel, text):
        (self.dir / rel).parent.mkdir(parents=True, exist_ok=True)
        (self.dir / rel).write_text(text)

    def commit(self, msg):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg)

    def check(self, ref="base"):
        """As the lint job runs it: the base commit's copy of the script."""
        script = self.dir.parent / (self.dir.name + "-ratchets.py")
        self.addCleanup(lambda: script.unlink(missing_ok=True))
        script.write_text(self.git("show", "base:.github/scripts/ratchets.py"))
        r = subprocess.run(["python3", "-B", str(script), ref], cwd=self.dir, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def test_a_change_cannot_loosen_its_own_gate(self):
        # the counter, the source-file pattern and this script all come from the base commit
        for rel, text in (("scripts/raw-literals.sh", "exit 0\n"),
                          ("scripts/measure/scorecard.py", 'import re\nSOURCE = re.compile("^$")\nNOT_SOURCE = SOURCE\n'),
                          (".github/scripts/ratchets.py", "print('ok')\n")):
            self.put(rel, text)
            self.put("web/src/a.css", "a { color: #fff; background: #000; border-color: #111; }\n")
            self.put("src/big.rs", "x\n" * 2601)
            self.commit("loosen " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, rel)
            self.assertIn("a.css", out, rel)
            self.assertIn("src/big.rs", out, rel)
            self.git("reset", "-q", "--hard", "base")

    def test_changelog_md_changes_only_in_a_fold(self):
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n")
        self.put("changelog.d/old.md", "- Waiting to fold.\n")
        self.put("Cargo.toml", 'version = "0.1.1"\n')
        self.commit("changelog")
        self.git("tag", "-f", "base")
        # an edit of CHANGELOG.md alone fails, and names the folder to use instead
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n- New.\n")
        self.commit("edit")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("changelog.d/", out)
        # a fragment alone passes
        self.git("reset", "-q", "--hard", "base")
        self.put("changelog.d/new.md", "- New.\n")
        self.commit("fragment")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        # a fold (CHANGELOG.md, a fragment gone, the version files) passes; with a code file too, it fails
        self.git("reset", "-q", "--hard", "base")
        self.put("CHANGELOG.md", "# Changelog\n\n## 0.1.2\n\n- Old.\n- Waiting to fold.\n")
        (self.dir / "changelog.d/old.md").unlink()
        self.put("Cargo.toml", 'version = "0.1.2"\n')
        self.commit("fold")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        self.put("src/code.rs", "fn f() {}\n")
        self.commit("and code")
        self.assertEqual(self.check()[0], 1)

    def test_a_version_bump_with_no_fragment_passes(self):
        # the lines are already under "## Next" and changelog.d/ is empty: --version only renames the heading
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n\n## 0.1.1\n\n- Older.\n")
        self.put("Cargo.toml", 'version = "0.1.1"\n')
        self.commit("changelog")
        self.git("tag", "-f", "base")
        self.put("CHANGELOG.md", "# Changelog\n\n## 0.1.2\n\n- Old.\n\n## 0.1.1\n\n- Older.\n")
        self.put("Cargo.toml", 'version = "0.1.2"\n')
        self.commit("bump")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_changelog_d_holds_only_top_level_lowercase_fragments(self):
        # the fold reads changelog.d/*.md only: any other file there is a line that never ships
        for rel, code in (("changelog.d/note.txt", 1), ("changelog.d/UP.MD", 1), ("changelog.d/sub/s.md", 1),
                          ("changelog.d/Mixed-Case.md", 1), ("changelog.d/a-slug-2.md", 0), ("changelog.d/.gitkeep", 0)):
            with self.subTest(rel):
                self.git("reset", "-q", "--hard", "base")
                self.put(rel, "- A line.\n")
                self.commit("add " + rel)
                got, out = self.check()
                self.assertEqual(got, code, out)
                if code:
                    self.assertIn(rel, out)

    def test_a_non_ascii_fragment_name_is_refused(self):
        # git quotes such a name ("changelog.d/\303\251t\303\251.md") unless the diff is read with -z
        self.put("changelog.d/été.md", "- A line.\n")
        self.commit("non-ascii")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("changelog.d/été.md", out)

    def test_a_file_named_like_an_option_still_counts(self):
        self.put("web/src/-b.css", "b { color: #abc; }\n")
        self.commit("dash file")
        self.assertEqual(self.check()[0], 1)

    def test_the_first_landing_runs_the_checkout_s_copy(self):
        # main before this gate has no ratchets.py at HEAD^: the step falls back to the checkout's copy
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn('git cat-file -e HEAD^:.github/scripts/ratchets.py', ci)
        self.assertIn('|| cp .github/scripts/ratchets.py', ci)

    def test_no_base_commit_says_so_in_one_line(self):
        code, out = self.check("no-such-ref")
        self.assertEqual(code, 2)
        self.assertEqual(out.strip().count("\n"), 0, out)
        self.assertIn("no base commit", out)

    def test_main_over_its_baseline_does_not_block_an_unrelated_change(self):
        self.put("README.md", "hi\n")
        self.commit("docs")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_a_count_above_the_base_fails(self):
        self.put("web/src/a.css", "a { color: #fff; background: #000; border-color: #111; }\n")
        self.commit("one more hex")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("a.css", out)

    def test_a_new_file_with_a_literal_fails(self):
        self.put("web/src/b.css", "b { color: #abc; }\n")
        self.commit("new literal")
        self.assertEqual(self.check()[0], 1)

    def test_a_file_that_grows_fails_and_one_that_shrinks_passes(self):
        self.put("src/big.rs", "x\n" * 2601)
        self.commit("grow")
        self.assertEqual(self.check()[0], 1)
        self.put("src/big.rs", "x\n" * 2400)
        self.commit("shrink")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_a_new_file_over_the_limit_fails(self):
        self.put("src/new.rs", "x\n" * 2001)
        self.commit("big new file")
        self.assertEqual(self.check()[0], 1)

    def test_a_baseline_may_catch_up_with_the_base_s_own_count(self):
        # main is over its baselines (a.css 2 hex, big.rs 2,600 lines): writing those numbers down loosens nothing,
        # since the gate already allows them; one more, or a file the base never had, still fails
        self.put("scripts/raw-literals.baseline", "hex a.css 2\n")
        self.put("scripts/file-sizes.baseline", "# header\n2600 src/big.rs\n1700 src/mid.rs\n")
        self.commit("catch up")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        for rel, text in (("scripts/raw-literals.baseline", "hex a.css 3\n"), ("scripts/raw-literals.baseline", "hex b.css 1\n"),
                          ("scripts/file-sizes.baseline", "2601 src/big.rs\n")):
            self.git("reset", "-q", "--hard", "base")
            self.put(rel, text)
            self.commit("too far " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, text)
            self.assertIn(rel, out)
        self.git("reset", "-q", "--hard", "base")

    def test_a_baseline_may_shrink_but_never_grow(self):
        self.put("scripts/dead-click.baseline", "")
        self.put("scripts/raw-literals.baseline", "")
        self.put("web/src/a.css", "a { }\n")
        self.commit("fixed")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        for rel, text in (("scripts/dead-click.baseline", "s|div.b|B\n"), ("scripts/raw-literals.baseline", "hex a.css 5\n"),
                          ("scripts/file-sizes.baseline", "2700 src/big.rs\n")):
            self.git("checkout", "-q", "base", "--", ".")
            self.put(rel, text)
            self.commit("loosen " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, rel)
            self.assertIn(rel, out)
            self.git("reset", "-q", "--hard", "base")


if __name__ == "__main__":
    unittest.main()
