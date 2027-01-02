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

    def test_ci_guard_protects_all_gate_scripts(self):
        guard = (ROOT / ".github/workflows/ci-guard.yml").read_text()
        pat = re.search(r"grep -E '([^']+)'", guard).group(1)
        gate_re = re.compile(pat)
        for path in (
            ".github/workflows/ci.yml",
            ".github/scripts/ratchets.py",
            ".github/scripts/comment-check.py",
            ".gitleaks.toml",
            "scripts/raw-literals.sh",
            "scripts/raw-literal-ratchet.sh",
            "scripts/file-size-ratchet.sh",
            "scripts/fn-sizes.py",
            "scripts/arch-edges.py",
            "scripts/arch-ratchet.py",
            "scripts/test-deadlines.py",
        ):
            self.assertRegex(path, gate_re, f"{path} is not protected by ci-guard.yml")
        for ordinary in ("web/src/App.tsx", "crates/nunchiro-core/src/api.rs", "scripts/pre-pr.sh"):
            self.assertNotRegex(ordinary, gate_re, f"{ordinary} should not trigger ci-guard.yml")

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

    def test_an_unready_pull_request_runs_no_macos_web_job(self):
        # the merge queue runs the web job on the tree that lands; a pull request's own run only repeated it
        ready = ("needs.changes.outputs.ready == 'true' && needs.changes.outputs.docs_only != 'true'"
                 " && needs.changes.outputs.web_repeat != 'true'")
        self.assertEqual(self.cond(self.job("web")), f"!cancelled() && {ready} && needs.watch-web.outputs.result != 'ok'"
                         " && needs.watch-web.outputs.result != 'red'")
        self.assertNotIn("id: webtests", self.job("changes"))
        self.assertNotRegex(self.job("gate"), r"changes\.outputs\.web\b(?!_)")
        self.assertNotRegex(self.job("changes").split("\n    steps:", 1)[0], r"\n      web:")
        # one switch for the whole job: when it runs, the core set runs (no Playwright-less half on macOS)
        self.assertNotIn("playwright", self.job("changes").split("\n    steps:", 1)[0])
        self.assertNotIn("needs.changes.outputs.playwright", self.job("web"))
        self.assertNotIn("cargo build -q -p nunchiro", self.job("web"))
        # the copies start only when the first judge named the job, which a skipped job never is
        self.assertEqual(self.cond(self.job("web-2")), "${{ !cancelled() && needs.runner-1.outputs.web == 'true' }}")
        self.assertEqual(self.cond(self.job("web-3")), "${{ !cancelled() && needs.runner-2.outputs.web == 'true' }}")

    def test_the_gate_lets_only_an_unready_pull_request_leave_the_web_job_out(self):
        idle = {"route": "skipped", "watch-idle": "skipped", "watch-rust": "skipped", "watch-web": "skipped",
                **{f"{job}-{n}": "skipped" for job in self.RETRY for n in (2, 3)}, "runner-1": "skipped", "runner-2": "skipped"}
        out = {**idle, "rust-build": "skipped", "rust-test": "skipped", "app": "skipped", "web": "skipped"}
        self.assertTrue(self.gate(out, event="pull_request", ready="false"))
        # only the web job is left out from here on, so that no other skipped job hides a rule that lets it through
        web = {**idle, "web": "skipped"}
        self.assertTrue(self.gate(web, event="pull_request", ready="false"))
        for ready in ("true", ""):
            self.assertFalse(self.gate(web, event="pull_request", ready=ready), f"the label asked for the run: {ready}")
        for event in ("push", "workflow_dispatch", ""):
            for ready in ("true", "false", ""):
                self.assertFalse(self.gate(web, event=event, ready=ready), f"{event} ready={ready}")
        # window code only, or what a push may leave out, lets no other run pass without it
        for flag in ("web_only", "web_repeat", "tested", "queued"):
            self.assertFalse(self.gate(web, **{flag: "true"}), flag)
        # a web job that ran and did not pass is red on a pull request too
        for result in ("failure", "cancelled", "abandoned"):
            self.assertFalse(self.gate({**out, "web": result}, event="pull_request", ready="false"), result)
        # in the merge queue the web tests stay required: skipped, without a result, or not passed is red, also when an
        # output of `changes` is wrong or missing
        for result in ("skipped", "", None, "failure", "cancelled", "abandoned"):
            for ready in ("true", "false", ""):
                self.assertFalse(self.gate({**idle, "web": result}, ready=ready), f"{result} ready={ready}")
        # the MacBook's result counts only as its watcher's `ok`
        for watch in ("skipped", "failure", ("success", ""), ("success", "fallback")):
            self.assertFalse(self.gate({**idle, "web": "skipped", "watch-web": watch}), watch)
        self.assertTrue(self.gate({**idle, "web": "skipped", "watch-web": ("success", "ok")}))

    def test_the_page_free_specs_run_on_linux_on_every_run(self):
        step = next(s for s in self.steps(self.job("lint")) if s.startswith("name: Page-free web specs"))
        self.assertIn("run: .github/scripts/web-core.sh --config ../.github/scripts/page-free.config.ts\n", step)
        self.assertIn("WEB_CORE_LIST: .github/scripts/page-free.txt", step)
        self.assertNotIn("if:", step)
        self.assertRegex(self.job("lint"), r"^    runs-on: ubuntu-latest\n")
        config = (ROOT / ".github/scripts/page-free.config.ts").read_text()
        for absent in (r"\bglobalSetup\b", r"\bwebServer\b", r"^\s*import\b"):
            self.assertNotRegex(config, re.compile(absent, re.M))
        core = [l for l in (ROOT / "web/tests/core-set.txt").read_text().splitlines() if l and not l.startswith("#")]
        listed = [l for l in (ROOT / ".github/scripts/page-free.txt").read_text().splitlines() if l and not l.startswith("#")]
        self.assertTrue(listed)
        for line in listed:
            # bare names of whole files: a filter or a path that matches no title would pass unseen beside the other files
            self.assertRegex(line, r"^[\w.-]+\.spec\.ts$")
            spec = (ROOT / "web/tests" / line).read_text()
            # no page and no core: Playwright's own `test`, never the fixtures that start a core or open a window
            self.assertRegex(spec, r"import \{[^}]*\btest\b[^}]*\} from '@playwright/test'", line)
            self.assertNotRegex(spec, r"from '\./(fixtures|agent-pane|acp-fakes)'", line)
            self.assertNotRegex(spec, r"\{[^}]*\b(page|context|browser|request)\b[^}]*\}\s*\)\s*=>", line)
        # Every web/tests/i18n-*.spec.ts stands in page-free.txt or core-set.txt, or here with its reason.
        i18n_skip = {
            "i18n-callers-wired.spec.ts": "opens the built window and needs a core; runs in full.yml",
            "i18n-lazy-locales.spec.ts": "reads the built window and opens pages; runs in full.yml",
            "i18n-six-english-910.spec.ts": "opens pages in six languages against a live core; runs in full.yml",
            "i18n-translations-ui.spec.ts": "changes the language in a live window; runs in full.yml",
            "i18n-widgets-catalogue.spec.ts": "opens widgets in the built window; runs in full.yml",
        }
        covered = {l.split(" | ")[0] for l in listed + core}
        on_disk = {p.name for p in (ROOT / "web/tests").glob("i18n-*.spec.ts")}
        for name, reason in i18n_skip.items():
            self.assertIn(name, on_disk, f"stale i18n_skip entry: {name}")
            self.assertTrue(reason.strip(), f"i18n_skip entry {name} needs a reason")
        missing = sorted(on_disk - covered - set(i18n_skip))
        self.assertEqual(missing, [], f"i18n specs missing from page-free.txt or core-set.txt: {missing}")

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

    def test_helper_only_diff_triggers_app_job_and_swift_self_test(self):
        changes = self.job("changes")
        app_change = next(s for s in self.steps(changes) if s.startswith("id: app"))
        self.assertIn('scripts/check-app.sh --needed "origin/$BASE"', app_change)
        check_app = (ROOT / "scripts/check-app.sh").read_text()
        inputs = re.search(r'APP_INPUTS="([^"]+)"', check_app).group(1).split()
        self.assertIn("helper/", inputs)
        app_job = self.job("app")
        self.assertIn("sh helper/build-helper.sh", app_job)
        self.assertIn("--self-test --fixtures helper/Fixtures", app_job)

    # The QUEUE_MAC_JOBS switch: the two merge-queue jobs a self-hosted MacBook may take, each with the step list of its
    # GitHub-hosted twin (a YAML alias).
    MAC = {"rust-mac": ("rust", "rust-build", "rust_build_steps"), "web-mac": ("web", "web", "web_steps")}
    GATE_NEEDS = ["lint", "changes", "rust-linux", "route", "watch-idle", "watch-rust", "watch-web", "rust-build", "rust-test", "app", "web",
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
        self.assertIn("--partition hash:${{ matrix.partition }}/2\n", self.job("rust-test"))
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
        # `route`, then the idle check and the MacBook's watcher to their limits (the switch on: the MacBook job, the
        # build and both partitions, ran to its cap and did not end green). 355 minutes in all.
        def minutes(name):
            return int(re.search(r"^    timeout-minutes: (\d+)$", self.job(name), re.M).group(1))
        before = max(minutes("changes"), minutes("route")) + minutes("watch-idle") + minutes("watch-rust")
        longest = (before + 5 * 15 + limit["rust-build-2"] + limit["rust-test-2"] + limit["rust-build-3"] + limit["rust-test-3"]
                   + minutes("runner-1") + minutes("runner-2") + minutes("gate"))
        self.assertEqual(longest, 355)
        self.assertLessEqual(longest, 360)

    def test_an_intel_test_copy_never_runs_an_arm64_build_s_archive(self):
        # one archive name per architecture: an Intel job uploads and downloads `-x64`, an arm64 job never does
        self.assertIn(f"name: nextest-archive{self.ARCHIVE}\n", self.job("rust-build"))
        self.assertIn(f"name: nextest-archive{self.ARCHIVE}\n", self.job("rust-test"))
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
        self.assertEqual(re.search(r"^    needs: (.*)$", self.job("rust-build-3"), re.M).group(1), "[changes, route, runner-1, runner-2]")

    # The archive's name in the upload and in the download: one per hosted architecture, and none for the MacBook.
    ARCHIVE = "${{ runner.arch == 'X64' && '-x64' || '' }}"

    def test_the_macbook_runs_the_whole_rust_slot_in_one_job_and_its_archive_never_leaves_it(self):
        # A test binary holds paths of the machine that compiled it (env!("CARGO_MANIFEST_DIR"), CARGO_BIN_EXE_nunchiro),
        # and the MacBook's checkout is not at the hosted runners' path, nor at a second runner process's. Queue run
        # 46748721084: the MacBook built, the hosted build was skipped, and 894 of 1,828 tests of a hosted partition failed.
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^  ([a-z0-9-]+):\n", ci.split("\njobs:\n", 1)[1], re.M)
        needs = {name: "".join(re.findall(r"^    needs: (.*)$", self.job(name), re.M)) for name in names}
        # one MacBook Rust job, with one label: no MacBook build apart from MacBook tests, on one or two processes
        self.assertEqual([n for n in names if n.endswith("-mac")], ["rust-mac", "web-mac"])
        self.assertEqual(ci.count("self-hosted, macOS"), 2)
        self.assertNotIn("nunchiro-queue-mac-build", ci)
        self.assertNotIn("nunchiro-queue-mac-test", ci)
        # the build's steps, then on the MacBook only: both partitions from the archive that job just built, in its own
        # work folder, by the hosted test command without the partition
        steps = self.steps(self.job("rust-build"))
        up, mac_tests, first, done = steps[-4:]
        self.assertTrue(up.startswith("uses: actions/upload-artifact@"))
        self.assertTrue(done.startswith("name: mac-done"))
        for step in (first, self.steps(self.job("rust-test"))[-1]):  # also after a red test step
            self.assertIn("!cancelled()", step)
            self.assertIn("run: python3 -B .github/scripts/first-failures.py", step)
        self.assertTrue(mac_tests.startswith("name: cargo nextest run (both partitions, on the MacBook)\n"
                                             "        if: runner.environment == 'self-hosted'\n"))
        hosted = "\n".join(l for l in self.steps(self.job("rust-test"))[-2].splitlines() if not l.startswith("  #")) + "\n"
        command = " ".join(hosted.split("run: >-\n", 1)[1].split())
        self.assertTrue(command.endswith(" --test-threads 4 --partition hash:${{ matrix.partition }}/2"))
        expected_mac = command.replace(
            " --test-threads 4 --partition hash:${{ matrix.partition }}/2",
            ' --test-threads "${NUNCHIRO_MAC_TEST_THREADS:-num-cpus}"',
        )
        self.assertIn("\n          $RAM_TMP " + expected_mac + "\n", mac_tests + "\n")
        for step in (hosted, mac_tests):
            self.assertIn("NUNCHIRO_STAMPED_CORE: ${{ github.workspace }}/core-swap-stamped/nunchiro\n", step)
        self.assertNotIn("download-artifact", self.job("rust-build"))
        # the web job takes no archive either: it compiles the core in its own work folder (Playwright's global setup),
        # so `web-mac` may run on another runner process than the Rust job
        self.assertNotIn("-artifact@", self.job("web"))
        # the MacBook's archive is not uploaded: no job on another machine or in another folder can take it,
        # and a post-queue cache-warming push to main runs no tests that would download it
        self.assertIn("\n        if: ${{ runner.environment != 'self-hosted' && !(github.event_name == 'push' && needs.changes.outputs.queued == 'true') }}\n", up)
        self.assertIn(f"\n          name: nextest-archive{self.ARCHIVE}\n", up)
        down = next(s for s in self.steps(self.job("rust-test")) if "download-artifact@" in s)
        self.assertIn(f"\n          name: nextest-archive{self.ARCHIVE}\n", down + "\n")
        self.assertEqual(ci.count("nextest-archive${{"), 2)
        self.assertNotIn("'-mac'", ci)
        # a hosted test job, original or copy, waits for a hosted build of its own architecture and reads no watcher
        for name, build in (("rust-test", "rust-build"), ("rust-test-2", "rust-build-2"), ("rust-test-3", "rust-build-3")):
            self.assertIn(build, needs[name].strip("[]").split(", "), name)
            self.assertNotIn("watch-", "\n".join(l for l in self.job(name).splitlines() if not l.lstrip().startswith("#")), name)
        self.assertEqual(self.cond(self.job("rust-test")),
                         "${{ !cancelled() && needs.changes.outputs.queued != 'true' && needs.rust-build.result == 'success' }}")
        # the tests run as the runner's user: a runner started from an agent's seat is refused (it would hand the tests
        # the real Nunchiro home), and `git config --global` writes a file of this job, not the account's ~/.gitconfig
        self.assertIn('[ -z "${NUNCHIRO_HOME:-}${NUNCHIRO_TOKEN:-}${NUNCHIRO_SESSION:-}${NUNCHIRO_MACHINE:-}" ]\n', mac_tests)
        guard, config, run = (mac_tests.index(s) for s in ('export GIT_CONFIG_GLOBAL="$RUNNER_TEMP/gitconfig"\n',
                                                            "git config --global user.name ci", "$RAM_TMP cargo nextest run --archive-file"))
        self.assertLess(guard, config)
        self.assertLess(config, run)
        # offered only when the idle check found the one Rust runner free, and the watcher runs exactly then
        mac, idle = self.job("rust-mac"), self.job("watch-idle")
        offered = ("github.event_name == 'merge_group' && needs.route.outputs.rust == 'true'"
                   " && needs.changes.outputs.docs_only != 'true' && needs.changes.outputs.web_only != 'true'")
        self.assertEqual(self.cond(idle), offered)
        self.assertEqual(self.cond(mac), f"{offered} && needs.watch-idle.outputs.free == 'true'")
        self.assertEqual(self.cond(self.job("watch-rust")), self.cond(mac))
        self.assertIn("\n        run: .github/scripts/mac-idle.sh nunchiro-queue-mac-rust\n", idle)
        self.assertIn("\n    runs-on: [self-hosted, macOS, ARM64, nunchiro-queue-mac, nunchiro-queue-mac-rust]\n", mac)
        self.assertIn("\n    runs-on: ubuntu-latest\n", idle)
        self.assertEqual([l.split(" #")[0] for l in re.search(r"\n    permissions:\n((?:      .*\n)+)", idle).group(1).splitlines()],
                         ["      contents: read", "      actions: read"])
        # the whole hosted slot runs unless the MacBook's job finished green or a test failed there: its build, then its tests, then the copies
        self.assertTrue(self.cond(self.job("rust-build")).endswith(
            "&& needs.watch-rust.outputs.result != 'ok' && needs.watch-rust.outputs.result != 'red'"))
        self.assertEqual(needs["rust-build"], "[changes, route, watch-rust]")

    def test_a_test_that_failed_on_the_macbook_is_red_in_the_gate(self):
        red = ("success", "red")
        idle = {"rust-build": "skipped", "rust-test": "skipped", "app": "skipped", "web": "skipped"}
        for watch, slot in (("watch-rust", ("rust-build", "rust-test")), ("watch-web", ("web",))):
            # the hosted slot was skipped for it, and that is no pass, whatever the other outputs say
            self.assertFalse(self.gate({watch: red, **{job: "skipped" for job in slot}}), watch)
            self.assertFalse(self.gate({watch: red}), watch)
            for flag in ("docs_only", "web_only", "web_repeat", "tested", "queued"):
                for event in ("merge_group", "push", "pull_request"):
                    self.assertFalse(self.gate({**idle, watch: red}, event=event, ready="false", **{flag: "true"}), f"{watch} {flag} {event}")
        self.assertFalse(self.gate({**idle, "app": "success", "watch-rust": ("success", "ok"), "watch-web": red}))
        self.assertTrue(self.gate({**idle, "app": "success", "watch-rust": ("success", "ok"), "watch-web": ("success", "ok")}))

    def test_the_watcher_knows_each_test_step_by_its_name(self):
        # A step that is renamed here only would fall back to a hosted run again, and nobody would see why.
        watch = (ROOT / ".github/scripts/mac-watch.sh").read_text()
        known = json.loads(re.search(r"^tests='(\[.*?\])'$", watch, re.M | re.S).group(1))
        names = []
        for job in ("rust-build", "web"):
            for step in self.steps(self.job(job)):
                name = re.match(r"(?:name|run): (.*?)(?: #.*)?\n", step)
                if name and re.search(r"nextest run|web-core\.sh|check-cli-docs\.sh|scenario-tests\.sh", name.group(1)):
                    names.append(name.group(1) if step.startswith("name") else f"Run {name.group(1)}")
        self.assertEqual(known, names)
        self.assertEqual(len(known), 4)

    def test_the_gate_takes_the_macbook_s_rust_slot_only_whole(self):
        ok, fallback = ("success", "ok"), ("success", "fallback")
        whole = {"watch-rust": ok, "rust-build": "skipped", "rust-test": "skipped"}
        # the MacBook built and ran both partitions: the hosted build and tests are skipped together
        self.assertTrue(self.gate(whole))
        for idle in ("skipped", "failure", "cancelled"):
            self.assertTrue(self.gate({**whole, "watch-idle": idle}), idle)
        # never the tests alone: skipped hosted tests after a hosted build are red, whatever the watcher said
        self.assertFalse(self.gate({"watch-rust": ok, "rust-test": "skipped"}))
        # the MacBook's job failed for real, was not picked up, or its watcher died: green only through the whole hosted
        # slot, and red with any part of it
        for watch in (fallback, ("success", ""), "failure", "cancelled", "skipped"):
            self.assertTrue(self.gate({"watch-rust": watch}), watch)
            self.assertFalse(self.gate({**whole, "watch-rust": watch}), watch)
            self.assertFalse(self.gate({"watch-rust": watch, "rust-test": "skipped"}), watch)
            for job in ("rust-build", "rust-test"):
                for result in ("failure", "cancelled"):
                    self.assertFalse(self.gate({"watch-rust": watch, job: result}), f"{watch} {job} {result}")
        # the hosted slot after a MacBook failure got no runner: its copies, as without the switch
        judged = ("success", {"build": "true", "app": "false", "web": "false", "test": "true"})
        gone = {"watch-rust": fallback, "rust-build": "abandoned", "rust-test": "skipped"}
        self.assertFalse(self.gate(gone))
        self.assertTrue(self.gate({**gone, "runner-1": judged}))
        self.assertFalse(self.gate({**gone, "runner-1": judged, "rust-test-2": "failure"}))
        # the summary says who ran the slot, not "skipped"
        needs = {name: {"result": "skipped" if name[-2:] in ("-2", "-3") or name.startswith("runner-") or name in ("rust-build", "rust-test") else "success",
                        "outputs": {}} for name in self.GATE_NEEDS}
        needs["changes"]["outputs"] = {"app": "true", "docs_only": "false", "web_only": "false", "web": "true", "ready": "true"}
        needs["watch-rust"]["outputs"] = {"result": "ok"}
        r = self.gate_step(needs, "merge_group")
        self.assertEqual(r.returncode, 0, r.stdout)
        self.assertIn("- rust-build: passed on the MacBook (rust-mac)\n- rust-test: passed on the MacBook (rust-mac)\n", r.stdout)
        needs["watch-rust"]["outputs"] = {"result": "fallback"}
        self.assertIn("- rust-test: skipped\n", self.gate_step(needs, "merge_group").stdout)

    def test_the_run_says_where_each_macos_job_ran_and_for_how_long(self):
        # after `gate`, never needed by it: the required check gains no token and no way to fail
        where = self.job("where")
        self.assertIn("\n    needs: [gate]\n", "\n" + where)
        self.assertEqual(self.cond(where), "always() && github.event_name == 'merge_group'")
        self.assertIn('\n      - run: .github/scripts/job-times.sh | tee -a "$GITHUB_STEP_SUMMARY"\n', where)
        self.assertNotIn("permissions", self.job("gate"))
        mac = ["self-hosted", "macOS", "ARM64", "nunchiro-queue-mac"]
        jobs = {"jobs": [
            {"name": "lint", "status": "completed", "conclusion": "success", "labels": ["ubuntu-latest"], "runner_name": "GitHub Actions 1",
             "created_at": "2026-01-01T10:00:00Z", "started_at": "2026-01-01T10:00:05Z", "completed_at": "2026-01-01T10:02:00Z"},
            {"name": "rust-mac", "status": "completed", "conclusion": "failure", "runner_name": "owners-macbook",
             "labels": mac + ["nunchiro-queue-mac-rust"],
             "created_at": "2026-01-01T10:00:10Z", "started_at": "2026-01-01T10:00:14Z", "completed_at": "2026-01-01T10:25:20Z"},
            {"name": "rust-build", "status": "completed", "conclusion": "success", "labels": ["macos-latest"], "runner_name": "GitHub Actions 9",
             "created_at": "2026-01-01T10:26:00Z", "started_at": "2026-01-01T10:33:30Z", "completed_at": "2026-01-01T10:48:00Z"},
            {"name": "rust-test (2)", "status": "completed", "conclusion": "success", "labels": ["macos-latest"], "runner_name": "GitHub Actions 4",
             "created_at": "2026-01-01T10:48:10Z", "started_at": "2026-01-01T10:48:20Z", "completed_at": "2026-01-01T10:57:20Z"},
            {"name": "web-mac", "status": "queued", "conclusion": None, "runner_name": "", "created_at": "2026-01-01T10:00:10Z",
             "labels": mac + ["nunchiro-queue-mac-web"], "started_at": None, "completed_at": None},
            {"name": "app", "status": "completed", "conclusion": "skipped", "labels": [], "runner_name": None,
             "created_at": "2026-01-01T10:00:10Z", "started_at": "2026-01-01T10:00:10Z", "completed_at": "2026-01-01T10:00:10Z"}]}
        with tempfile.TemporaryDirectory() as d:
            Path(d, "gh").write_text("#!/bin/sh\necho \"$*\" > \"$CALLS\"\ncat \"$REPLY\"\n")
            Path(d, "gh").chmod(0o755)
            Path(d, "reply").write_text(json.dumps(jobs))
            env = {"PATH": f"{d}{os.pathsep}{os.environ['PATH']}", "REPLY": f"{d}/reply", "CALLS": f"{d}/calls",
                   "REPO": "o/r", "RUN_ID": "7", "ATTEMPT": "2", "GH_TOKEN": "t"}
            r = subprocess.run([str(ROOT / ".github/scripts/job-times.sh")], capture_output=True, text=True, timeout=30, env=env)
            self.assertEqual((r.returncode, Path(d, "calls").read_text()), (0, "api repos/o/r/actions/runs/7/attempts/2/jobs?per_page=100\n"))
            self.assertEqual(r.stdout.splitlines()[2:], [
                "| rust-mac | MacBook | 4 | 1506 | failure |",
                "| rust-build | macos-latest | 450 | 870 | success |",
                "| rust-test (2) | macos-latest | 10 | 540 | success |",
                "| web-mac | MacBook | - | - | queued: no runner took it |"])
            self.assertNotIn("owners-macbook", r.stdout, "the runner's own name stays out of the summary")
            # a failed read prints no table and fails nothing
            Path(d, "reply").write_text("not json")
            r = subprocess.run([str(ROOT / ".github/scripts/job-times.sh")], capture_output=True, text=True, timeout=30, env=env)
            self.assertEqual((r.returncode, r.stdout.count("|")), (0, 0))

    def test_a_job_list_read_asks_for_a_whole_page(self):
        # a run has more jobs than the API's default page of 30 (the matrix legs and the copies count)
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        reads = re.findall(r'actions/runs/[^/"]+/jobs[^" ]*', ci)
        self.assertEqual(len(reads), 2)
        for read in reads:
            self.assertTrue(read.endswith("/jobs?per_page=100"), read)

    # Swatinem/rust-cache v2.9.3: its key holds os.arch() (src/config.ts: `key += -${runnerOS}-${runnerArch}`), so an
    # Intel job's restore finds no arm64 cache. Before changing this pin, read the new version's key.
    RUST_CACHE = "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0"
    MAC_ACTIONS = {"actions/checkout", "Swatinem/rust-cache", "taiki-e/install-action", "pnpm/action-setup",
                   "actions/setup-node", "actions/upload-artifact", "actions/download-artifact", "actions/cache"}

    # Where the pnpm store is cached. The lists that a self-hosted Mac shares cache it on GitHub's runners only.
    PNPM_CACHE = {"rust-build": "runner.arch == 'ARM64' && runner.environment == 'github-hosted'",
                  "web": "runner.arch == 'ARM64' && runner.environment == 'github-hosted'",
                  "app": "runner.arch == 'ARM64'"}

    def test_a_self_hosted_mac_uploads_no_pnpm_store(self):
        # its store stays on its disk, and no other run can read the copy that a merge-queue run saves
        for _, twin, _ in self.MAC.values():
            (step,) = [s for s in self.steps(self.job(twin)) if "actions/setup-node@" in s]
            cond = re.search(r"\n          cache: \$\{\{ (.*) && 'pnpm' \|\| '' \}\}(?:\n|$)", step).group(1)
            terms = [re.fullmatch(r"runner\.(arch|environment) == '([^']+)'", t).groups() for t in cond.split(" && ")]
            cached = lambda **runner: all(runner[key] == want for key, want in terms)
            self.assertTrue(cached(arch="ARM64", environment="github-hosted"), twin)
            self.assertFalse(cached(arch="X64", environment="github-hosted"), twin)
            self.assertFalse(cached(arch="ARM64", environment="self-hosted"), twin)
        # with an empty `cache`, setup-node v7 caches by itself only when package.json names npm
        self.assertTrue(json.loads((ROOT / "package.json").read_text())["packageManager"].startswith("pnpm@"))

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
                    self.assertIn(f"\n          cache: ${{{{ {self.PNPM_CACHE[base]} && 'pnpm' || '' }}}}\n", step + "\n", base)
                if action == "actions/cache":
                    # Playwright's browsers: this key holds no architecture, and an arm64 browser does not start on Intel
                    self.assertIn("\n        if: runner.arch == 'ARM64'\n", step, base)
        self.assertLessEqual({"Swatinem/rust-cache", "actions/setup-node", "actions/cache"}, seen)

    def test_the_gate_says_which_runner_ran_each_try(self):
        # run 46709933213: the arm64 build passed, both test partitions got no runner after 15 minutes
        real = json.loads(self.REAL_NEEDS[46709933213])
        needs = {name: real.get(name, {"result": "success" if name == "rust-linux" else "skipped", "outputs": {}})
                 for name in self.GATE_NEEDS}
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
        web = ("needs.changes.outputs.ready == 'true'"
               " && needs.changes.outputs.docs_only != 'true' && needs.changes.outputs.web_repeat != 'true'")
        self.assertEqual(self.cond(self.job("rust-build")), f"!cancelled() && {build} && needs.watch-rust.outputs.result != 'ok'"
                         " && needs.watch-rust.outputs.result != 'red'")
        self.assertEqual(self.cond(self.job("web")), f"!cancelled() && {web} && needs.watch-web.outputs.result != 'ok'"
                         " && needs.watch-web.outputs.result != 'red'")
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
        # the Rust job is the build and both partitions: 45 minutes, which the longest chain above still holds
        for slot, (job, minutes) in {"rust": ("rust-mac", 45), "web": ("web-mac", 30)}.items():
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
            # the Rust job also waits for the idle check (a Linux job); nothing else
            self.assertTrue(job.startswith("    needs: [changes, route%s]\n" % (", watch-idle" if slot == "rust" else "")), name)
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
            # a step that may fail unseen would let `mac-done` pass after a failed build or test
            for step in steps:
                self.assertNotIn("continue-on-error", step, name)

    def test_a_shared_list_writes_git_s_global_settings_only_to_a_file_of_the_job(self):
        # on the MacBook the runner's account is a person's: `git config --global` there would rewrite its ~/.gitconfig
        guard = 'export GIT_CONFIG_GLOBAL="$RUNNER_TEMP/gitconfig"\n'
        keep = 'echo "GIT_CONFIG_GLOBAL=$GIT_CONFIG_GLOBAL" >> "$GITHUB_ENV"\n'
        for _, twin, _ in self.MAC.values():
            kept = False  # an earlier step handed the file to the steps after it
            for step in self.steps(self.job(twin)):
                step = "".join(l + "\n" for l in step.splitlines() if not l.lstrip().startswith("#"))  # code only
                before, call, _ = step.partition("git config --global")
                if call:
                    self.assertTrue(kept or guard in before, f"{twin}: {step}")
                kept = kept or (guard in step and keep in step)
        # the web list's later steps (the scenario suite) commit, so the identity must reach them through the same file
        (identity,) = [s for s in self.steps(self.job("web")) if "git config --global" in s]
        self.assertIn(keep, identity.partition("git config --global")[0])

    def test_the_gate_never_waits_for_the_macbook(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        names = re.findall(r"^  ([a-z0-9-]+):\n", ci.split("\njobs:\n", 1)[1], re.M)
        needs = {name: "".join(re.findall(r"^    needs: (.*)$", self.job(name), re.M)) for name in names}
        self.assertEqual(needs["gate"], "[%s]" % ", ".join(self.GATE_NEEDS))
        # a job the MacBook does not pick up stays queued for 24 hours: nothing may need one, so nothing the gate needs can
        for name, listed in needs.items():
            self.assertNotRegex(listed, r"-mac\b", name)
        self.assertIn("&& needs.watch-rust.outputs.result != 'ok'", self.cond(self.job("rust-build")))
        self.assertIn("&& needs.watch-web.outputs.result != 'ok'", self.cond(self.job("web")))
        # the hosted tests run after the hosted build only: the MacBook's green skips both
        self.assertEqual(self.cond(self.job("rust-test")),
                         "${{ !cancelled() && needs.changes.outputs.queued != 'true' && needs.rust-build.result == 'success' }}")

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
        push = {"route": "skipped", "watch-rust": "skipped", "watch-web": "skipped"}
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
        46709933213: '{"lint":{"result":"success","outputs":{}},"changes":{"result":"success","outputs":{"app":"false","docs_only":"false","web_only":"false","web":"true","playwright":"true","ready":"true"}},"route":{"result":"skipped","outputs":{}},"watch-rust":{"result":"skipped","outputs":{}},"watch-web":{"result":"skipped","outputs":{}},"rust-build":{"result":"success","outputs":{}},"rust-test":{"result":"abandoned","outputs":{}},"app":{"result":"skipped","outputs":{}},"web":{"result":"success","outputs":{}}}',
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
            # the jobs that did not exist then: skipped for optional retries/watchers, success for required Linux jobs
            needs = {name: real.get(name, {"result": "success" if name == "rust-linux" else "skipped", "outputs": {}})
                     for name in self.GATE_NEEDS}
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
        needs["changes"]["outputs"] = {"app": "true", "docs_only": "false", "web_only": "false",
                                       "ready": "true", "tested": "", **changes}
        for name, result in dict(results).items():
            result, output = result if isinstance(result, tuple) else (result, None)
            needs[name] = {"result": result, "outputs": output if isinstance(output, dict) else {"result": output} if output else {}}
        return self.run_gate(needs, event)

    def test_the_gate_takes_a_macbook_result_only_from_its_watcher(self):
        off = {"route": "skipped", "watch-rust": "skipped", "watch-web": "skipped"}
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
            self.assertTrue(self.gate({"watch-rust": result, "watch-web": result}), result)
            self.assertFalse(self.gate({"watch-rust": result, "rust-build": "skipped"}), result)
            self.assertFalse(self.gate({"watch-web": result, "web": "skipped"}), result)
        # the MacBook built or tested it: only its own hosted twin may be skipped, and only on the watcher's `ok`
        self.assertTrue(self.gate({"watch-rust": ok, "rust-build": "skipped", "watch-web": fallback}))
        self.assertTrue(self.gate({"watch-web": ok, "web": "skipped", "watch-rust": fallback}))
        self.assertTrue(self.gate({"watch-rust": ok, "rust-build": "skipped", "watch-web": ok, "web": "skipped"}))
        self.assertFalse(self.gate({"watch-rust": fallback, "rust-build": "skipped", "watch-web": ok}))
        self.assertFalse(self.gate({"watch-web": fallback, "web": "skipped", "watch-rust": ok}))
        self.assertFalse(self.gate({"watch-rust": ok, "watch-web": ok, "app": "skipped"}))
        # a hosted failure after a fallback is red, and the tests of a MacBook build must still pass
        self.assertFalse(self.gate({"watch-rust": fallback, "rust-build": "failure", "rust-test": "skipped"}))
        self.assertFalse(self.gate({"watch-web": fallback, "web": "failure"}))
        for result in ("failure", "cancelled"):
            self.assertFalse(self.gate({"watch-rust": ok, "rust-build": "skipped", "rust-test": result}), result)
        # the MacBook's job ran both partitions too: test_the_gate_takes_the_macbook_s_rust_slot_only_whole
        self.assertTrue(self.gate({"watch-rust": ok, "rust-build": "skipped", "rust-test": "skipped"}))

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

    def test_only_the_macbook_rust_job_stops_at_its_first_failure(self):
        import tomllib
        mac = self.steps(self.job("rust-build"))[-3]
        hosted = self.steps(self.job("rust-test"))[-2]
        self.assertIn("\n          NEXTEST_PROFILE: mac", mac)
        self.assertNotIn("NEXTEST_PROFILE", hosted)
        conf = tomllib.loads((ROOT / "scripts/nextest.toml").read_text())
        self.assertIs(conf["profile"]["mac"]["fail-fast"], True)
        self.assertIs(conf["profile"]["default"]["fail-fast"], False)
        self.assertEqual(conf["profile"]["mac"]["retries"], 0)
        self.assertIn({"filter": "package(nunchiro-core) & binary(flow_control)", "test-group": "flow-control"},
                      conf["profile"]["mac"]["overrides"])

    def test_the_ram_disk_is_off_in_the_queue_until_its_variable_says_on(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        mac = self.steps(self.job("rust-build"))[-3]
        self.assertIn("\n          RAM_TMP: ${{ vars.QUEUE_MAC_RAM_TMP == 'on' && 'python3 -B scripts/ram-tmp.py' || '' }}", mac)
        code = "\n".join(l for l in ci.splitlines() if not l.lstrip().startswith("#"))
        self.assertEqual((code.count("ram-tmp"), code.count("RAM_TMP")), (1, 3), "in this one step only, never on a hosted runner")
        for word, before in (("", []), ("printf <%s>", ["<cargo>"])):
            out = subprocess.run(["bash", "-ec", '$RAM_TMP cargo nextest "a b"'], capture_output=True, text=True,
                                 env={"PATH": "/usr/bin:/bin", "RAM_TMP": word, "BASH_FUNC_cargo%%": '() { echo "$1:$2"; }'}).stdout
            self.assertEqual(out, "nextest:a b\n" if not word else "<cargo><nextest><a b>")

    def test_exactly_two_tests_run_once_more_after_a_failure(self):
        # A third name needs the owner's yes, and a change of this test that a reader sees.
        import tomllib
        conf = tomllib.loads((ROOT / "scripts/nextest.toml").read_text())
        rules = [o for p in conf["profile"].values() for o in p.get("overrides", []) if "retries" in o or "flaky-result" in o]
        self.assertEqual([p.get("retries", 0) for p in conf["profile"].values()], [0] * len(conf["profile"]))
        self.assertEqual([(o["retries"], " ".join(o["filter"].split())) for o in rules], [(1, (
            "(package(nunchiro-core) & test(=server::hands_jobs_tests::no_job_reaches_the_helper_once_its_stop_lease_run_or_protocol_says_no))"
            " | (package(nunchiro) & binary(machine_transport) & test(=an_answer_to_a_card_asks_first_after_a_restart))"))])
        for file, name in (("nunchiro-core/src/server/hands_jobs_tests.rs", "no_job_reaches_the_helper_once_its_stop_lease_run_or_protocol_says_no"),
                           ("nunchiro/tests/machine_transport.rs", "an_answer_to_a_card_asks_first_after_a_restart")):
            self.assertIn(f"fn {name}(", (ROOT / "crates" / file).read_text(), "renamed or gone: correct the override")
        self.assertNotRegex((ROOT / ".github/workflows/ci.yml").read_text(), r"NEXTEST_RETRIES|nextest run[^\n]*--retries")

    def test_the_modes_profile_holds_each_file_about_modes(self):
        import tomllib
        words = tomllib.loads((ROOT / "scripts/nextest.toml").read_text())["profile"]["modes"]["default-filter"]
        words = re.compile("|".join(re.findall(r"test\(/(.*)/\)", words)))
        core, left = ROOT / "crates/nunchiro-core", []
        for f in [*core.glob("src/**/*.rs"), *core.glob("tests/*.rs")]:
            text = f.read_text()
            module = "::".join(p for p in f.relative_to(core).with_suffix("").parts[1:] if p != "mod")
            names = [f"{module}::{n}" for n in re.findall(r"#\[test\]\s+fn (\w+)", text)]
            about = len(re.findall(r"PermMode|Canonical|FullAccess|bypassPermissions|start_mode|now_lower", text))
            # sessions/tests.rs holds tests of everything: its mode tests are found by their own names.
            if about >= 8 and module != "sessions::tests" and not all(map(words.search, names)):
                left.append(module)
        self.assertEqual(left, [], "add the module to [profile.modes] in scripts/nextest.toml")

    def test_the_tests_that_need_the_real_disk_get_it(self):
        import tomllib
        conf = tomllib.loads((ROOT / "scripts/nextest.toml").read_text())
        [rule] = conf["profile"]["default"]["scripts"]
        names = re.findall(r"test\(/\(\^\|::\)(\w+)\$/\)", "".join(rule["filter"].split()))
        self.assertEqual("|".join(f"test(/(^|::){n}$/)" for n in names), "".join(rule["filter"].split()))
        self.assertEqual(names, sorted(set(names)))
        rust = "".join(f.read_text() for f in (ROOT / "crates").rglob("*.rs") if "target" not in f.parts)
        for name in names:
            self.assertRegex(rust, rf"#\[test\]\s+fn {name}\(", "renamed or gone: correct the list")
        for named in ("two_switches_at_once_both_stay", "a_setting_saved_while_a_switch_flips_keeps_both", "concurrent_pins_all_survive",
                      "merge_rule_two_callers_at_once_leave_one_whole_choice", "concurrent_grants_are_all_kept",
                      "concurrent_team_save_applies_private_reach_to_exact_bot", "exit_with_pending_sends_keeps_the_core_answering",
                      "openrouter_meter_serializes_launches_and_refuses_corrupt_ledger"):
            self.assertIn(named, names)
        command = conf["scripts"]["setup"][rule["setup"]]["command"]
        with tempfile.TemporaryDirectory() as d:
            for disk, want in (("/var/some folder/T/", "TMPDIR=/var/some folder/T/\n"), (None, "")):
                env = Path(d) / "env"
                env.write_text("")
                run = subprocess.run(command, env={"PATH": "/usr/bin:/bin", "NEXTEST_ENV": str(env), **({"NUNCHIRO_DISK_TMPDIR": disk} if disk else {})})
                self.assertEqual((run.returncode, env.read_text()), (0, want))

    def test_a_red_playwright_step_still_runs_cli_docs_and_the_scenario_suite(self):
        steps = self.steps(self.job("web"))
        for cmd in ("run: scripts/check-cli-docs.sh", "run: scripts/scenario-tests.sh"):
            step = next(s for s in steps if s.startswith(cmd))
            self.assertIn("\n        if: ${{ !cancelled() && steps.pw.outcome == 'success' }}", step, cmd)
        done = next(s for s in steps if s.startswith("name: mac-done"))
        self.assertNotIn("cancelled", done)

    def test_ci_guard_protects_skip_deciders_and_architecture_ratchets(self):
        guard = (ROOT / ".github/workflows/ci-guard.yml").read_text()
        revert = (ROOT / ".github/scripts/auto-revert.sh").read_text()
        pattern = re.search(r"grep -E '([^']+)'", guard).group(1)
        revert_pattern = re.search(r"grep -E '([^']+)'", revert).group(1)
        self.assertEqual(revert_pattern, pattern, "auto-revert.sh must check the exact same gate paths as ci-guard.yml")
        rx = re.compile(pattern)
        for path in (
            ".github/workflows/ci.yml",
            ".gitleaks.toml",
            "scripts/raw-literal-ratchet.sh",
            "scripts/file-size-ratchet.sh",
            "scripts/raw-literals.sh",
            "scripts/docs-only.sh",
            "scripts/web-only.sh",
            "scripts/check-app.sh",
            "scripts/check-personal-data.sh",
            "scripts/check-messages.sh",
            "scripts/fn-sizes.py",
            "scripts/arch-edges.py",
            "scripts/arch-ratchet.py",
            "scripts/test-deadlines.py",
            "scripts/nextest.toml",
            "scripts/ram-tmp.py",
            "scripts/measure/scorecard.py",
        ):
            self.assertRegex(path, rx, f"ci-guard must protect {path}")
        for unrelated in ("scripts/pre-pr.sh", "web/src/App.tsx", "crates/nunchiro-core/src/lib.rs"):
            self.assertNotRegex(unrelated, rx, f"ci-guard should not match {unrelated}")

    def test_rust_linux_runs_pure_crate_tests_and_cross_clippy_on_pull_requests(self):
        job = self.job("rust-linux")
        self.assertIn("\n    runs-on: ubuntu-latest\n", job)
        self.assertEqual(re.search(r"^    needs: (.*)$", job, re.M).group(1), "[changes]")
        self.assertEqual(
            self.cond(job),
            "!cancelled() && needs.changes.outputs.docs_only != 'true' && needs.changes.outputs.web_only != 'true'",
        )
        self.assertIn("rustup target add aarch64-apple-darwin", job)
        self.assertIn("cargo test --locked -p nunchiro-vocab -p nunchiro-wire -p nunchiro-safety --features nunchiro-wire/schema", job)
        self.assertIn("cargo clippy --workspace --all-targets --target aarch64-apple-darwin -- -D warnings", job)
        self.assertIn("NUNCHIRO_RUSTC_SLOTS: '0'", job)
        # gate requires rust-linux on unready pull requests unless docs_only or web_only
        off = {"route": "skipped", "watch-rust": "skipped", "watch-web": "skipped"}
        self.assertFalse(self.gate({**off, "rust-linux": "skipped", "rust-build": "skipped", "rust-test": "skipped", "app": "skipped"},
                                   event="pull_request", ready="false"))
        self.assertFalse(self.gate({**off, "rust-linux": "failure"}, event="pull_request", ready="false"))
        self.assertTrue(self.gate({**off, "rust-linux": "skipped", "rust-build": "skipped", "rust-test": "skipped", "web": "skipped"},
                                  event="pull_request", ready="false", docs_only="true"))
        self.assertTrue(self.gate({**off, "rust-linux": "skipped", "rust-build": "skipped", "rust-test": "skipped", "app": "skipped"},
                                  event="pull_request", ready="false", web_only="true"))
        # on push(main), rust-linux runs (short-circuiting on exact cache-hit) so main always primes linux-rust-contracts
        self.assertTrue(self.gate({**off, "rust-build": "skipped", "rust-test": "skipped", "app": "skipped", "web": "skipped"},
                                  event="push", tested="true"))
        self.assertFalse(self.gate({**off, "rust-linux": "skipped", "rust-build": "skipped", "rust-test": "skipped", "app": "skipped", "web": "skipped"},
                                   event="push", tested="true"))
        self.assertFalse(self.gate({**off, "rust-linux": "skipped"}, event="push", tested="false", queued="true"))

    def test_workspace_clippy_runs_on_linux_only(self):
        rust = self.job("rust-build")
        self.assertEqual([s for s in self.steps(rust) if "cargo clippy" in s], [])
        off = {"route": "skipped", "watch-rust": "skipped", "watch-web": "skipped"}
        for bad in ("failure", "cancelled", "skipped"):
            self.assertFalse(self.gate({**off, "rust-linux": bad}, event="merge_group", ready="true"), bad)

    def test_queued_push_uses_exact_cache_hit_and_skips_unused_archive_steps(self):
        rust = self.job("rust-build")
        self.assertIn("id: rust_cache\n", rust)
        self.assertIn("steps.rust_cache.outputs.cache-hit != 'true'", rust)
        self.assertIn("steps.rust_cache.outputs.cache-hit == 'true'", rust)
        for cmd in ("cargo nextest archive --workspace", "cargo test --workspace --doc", "NUNCHIRO_BUILD=2 cargo build"):
            step = next(s for s in self.steps(rust) if cmd in s)
            self.assertIn("!(github.event_name == 'push' && needs.changes.outputs.queued == 'true')", step, cmd)
        warm = next(s for s in self.steps(rust) if "Warm dependency cache on post-queue push to main" in s)
        self.assertIn("github.event_name == 'push' && needs.changes.outputs.queued == 'true' && steps.rust_cache.outputs.cache-hit != 'true'", warm)
        self.assertIn("run: cargo build --locked --workspace --bin nunchiro --test chat_image_source\n", warm)
        app = self.job("app")
        self.assertIn("id: app_rust_cache\n", app)
        helper_step = next(s for s in self.steps(app) if "sh helper/build-helper.sh" in s)
        self.assertIn("!(github.event_name == 'push' && needs.changes.outputs.queued == 'true')", helper_step)
        check_app_step = next(s for s in self.steps(app) if "scripts/check-app.sh" in s)
        self.assertIn("!(github.event_name == 'push' && needs.changes.outputs.queued == 'true' && steps.app_rust_cache.outputs.cache-hit == 'true')", check_app_step)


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

    def test_raw_literals_counts_every_kind_crlf_and_dash_file(self):
        # Every counter kind (hex, col, fs, fsem, fsrem, rad, sh), CRLF line endings, selector '{', safe shadows,
        # tokens.css skip, and a dash-prefixed filename all produce exact expected counts.
        corpus = Path(tempfile.mkdtemp(prefix="raw-lit-corpus-"))
        self.addCleanup(shutil.rmtree, corpus)
        (corpus / "tokens.css").write_text(".t { color: #fff; font-size: 14px; }\n")
        (corpus / "-b.css").write_text(".dash { color: #abc; }\n")
        (corpus / "sample.css").write_bytes(
            b"#skip-selector { \r\n"
            b"  color: #123; background: #11223344;\r\n"
            b"  border-color: rgba(1, 2, 3, 0.5); fill: HSL(10, 20%, 30%);\r\n"
            b"  font-size: 0px; font-size: 13px; font-size: 1.2em; font-size: 0.9rem; font-size: 100%;\r\n"
            b"  border-radius: 0px; border-top-left-radius: 4px;\r\n"
            b"  box-shadow: none;\r\n"
            b"  box-shadow: var(--elev-low);\r\n"
            b"  box-shadow: 0 2px 4px rgba(0,0,0,0.2);\r\n"
            b"}\r\n"
        )
        (corpus / "code.tsx").write_text(
            "const s = { fontSize: 12, fontSize2: '1.5rem', borderRadius: 6, boxShadow: 'none' };\n"
            "el.style.boxShadow = '0 1px 2px #000';\n"
        )
        # Lone-CR must not split lines (grep splits on LF only); symlinks and dangling symlinks are skipped like `find -type f`.
        (corpus / "lonecr.css").write_bytes(b"a { color: #fff {\rfoo\nx { box-shadow: none\ry: 1 }\n")
        os.symlink(corpus / "-b.css", corpus / "link.css")
        os.symlink(corpus / "does-not-exist.css", corpus / "dangling.css")
        r = subprocess.run(["sh", str(ROOT / "scripts/raw-literals.sh"), str(corpus)],
                           capture_output=True, text=True, check=True)
        got = [line for line in r.stdout.splitlines() if line]
        self.assertEqual(got, [
            "hex -b.css 1",
            "hex code.tsx 1",
            "fs code.tsx 1",
            "rad code.tsx 1",
            "sh code.tsx 2",
            "hex lonecr.css 1",
            "sh lonecr.css 1",
            "hex sample.css 2",
            "col sample.css 3",
            "fs sample.css 1",
            "fsem sample.css 1",
            "fsrem sample.css 1",
            "rad sample.css 1",
            "sh sample.css 1",
        ])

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

    def test_a_file_that_grows_fails_and_one_that_shrinks_requires_tightening(self):
        self.put("src/big.rs", "x\n" * 2601)
        self.commit("grow")
        self.assertEqual(self.check()[0], 1)
        # shrinking below the recorded baseline (2500) without tightening fails
        self.put("src/big.rs", "x\n" * 2400)
        self.commit("shrink without tightening")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("tighten baseline", out)
        # lowering scripts/file-sizes.baseline in the same change passes
        self.put("scripts/file-sizes.baseline", "# header\n2400 src/big.rs\n1500 src/mid.rs\n")
        self.commit("tighten baseline")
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

    def test_function_shrink_requires_tightening_baseline(self):
        shutil.copy(ROOT / "scripts/fn-sizes.py", self.dir / "scripts/fn-sizes.py")
        body = "    let _ = 1;\n" * 120
        self.put("crates/nunchiro-core/src/big.rs", f"pub fn long_fn() {{\n{body}}}\n")
        self.put("architecture/fn-sizes.baseline", "122 crates/nunchiro-core/src/big.rs::long_fn\n")
        self.commit("fn baseline")
        self.git("tag", "-f", "base")
        # shrinking the touched function without lowering architecture/fn-sizes.baseline fails
        self.put("crates/nunchiro-core/src/big.rs", "pub fn long_fn() {\n" + ("    let _ = 1;\n" * 105) + "}\n")
        self.commit("shrink fn")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("tighten baseline (architecture/fn-sizes.baseline)", out)
        # tightening the baseline passes
        self.put("architecture/fn-sizes.baseline", "107 crates/nunchiro-core/src/big.rs::long_fn\n")
        self.commit("tighten fn baseline")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_rule_6_arch_ratchets_accept_reject_and_tighten_on_shrink(self):
        for rel in ("scripts/arch-edges.py", "scripts/arch-ratchet.py"):
            shutil.copy(ROOT / rel, self.dir / rel)
        self.put("architecture/layers.toml", (
            '[layers.L1]\nname = "platform"\nrank = 1\nmodules = ["store"]\n'
            '[layers.L2]\nname = "domains"\nrank = 2\nmodules = ["ledger"]\n'
            '[layers.L3]\nname = "registry"\nrank = 3\nmodules = ["sessions"]\n'
        ))
        self.put("crates/nunchiro-core/src/lib.rs", "mod store;\nmod ledger;\nmod sessions;\n")
        self.put("crates/nunchiro-core/src/store.rs", "pub fn save() {}\n")
        self.put("crates/nunchiro-core/src/ledger.rs", (
            "use crate::store::save;\n"
            "use crate::sessions::State;\n"
            "pub fn run() { save(); let _ = State; }\n"
            "#[cfg(test)]\nmod t {\n" + ("    fn a() {}\n" * 55) + "}\n"
        ))
        self.put("crates/nunchiro-core/src/sessions.rs", (
            "pub struct State;\n"
            "pub struct Sessions { pub a: usize }\n"
            "fn lock(s: std::sync::Mutex<crate::sessions::Sessions>) {}\n"
        ))
        # Stage source files so git ls-files in arch-ratchet.py sees them, then dump initial baselines cleanly
        self.git("add", "-A")
        edges = subprocess.run(["python3", "-B", "scripts/arch-edges.py", "--dump"], cwd=self.dir, check=True, capture_output=True, text=True).stdout
        self.put("architecture/back-edges.baseline", edges)
        subprocess.run(["python3", "-B", "scripts/arch-ratchet.py", "--dump-all"], cwd=self.dir, check=True, capture_output=True, text=True)
        self.commit("arch base")
        self.git("tag", "-f", "base")

        # 1. Clean downward change passes end-to-end
        self.put("crates/nunchiro-core/src/sessions.rs", (
            "use crate::store::save;\n"
            "pub struct State;\n"
            "pub struct Sessions { pub a: usize }\n"
            "fn lock(s: std::sync::Mutex<crate::sessions::Sessions>) { save(); }\n"
        ))
        self.commit("clean downward edge")
        self.assertEqual(self.check()[0], 0, self.check()[1])

        # 2. Reject: new forbidden back edge (L1 -> L3) fails end-to-end
        self.git("reset", "-q", "--hard", "base")
        self.put("crates/nunchiro-core/src/store.rs", "use super::sessions::State;\npub fn save() { let _ = State; }\n")
        self.commit("new back edge")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("forbidden new back edge `store` (L1) -> `sessions` (L3)", out)

        # 3. Reject: rising structural metric (R4 qualified Mutex<crate::sessions::Sessions>) fails end-to-end
        self.git("reset", "-q", "--hard", "base")
        self.put("crates/nunchiro-core/src/sessions.rs", (
            "pub struct State;\n"
            "pub struct Sessions { pub a: usize }\n"
            "fn lock(s: std::sync::Mutex<crate::sessions::Sessions>) {}\n"
            "fn lock2(s: std::sync::Mutex<crate::sessions::Sessions>) {}\n"
        ))
        self.commit("rose r4")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("r4_mutex_sessions_refs", out)

        # 4. Tighten-on-shrink: removing the back edge, inline tests, and R4 mention without re-dumping fails; re-dumping passes
        self.git("reset", "-q", "--hard", "base")
        self.put("crates/nunchiro-core/src/ledger.rs", "use crate::store::save;\npub fn run() { save(); }\n")
        self.put("crates/nunchiro-core/src/sessions.rs", "pub struct State;\npub struct Sessions { pub a: usize }\n")
        self.commit("shrink without redump")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("tighten architecture/back-edges.baseline", out)
        self.assertIn("tighten architecture/inline-tests.baseline", out)
        self.assertIn("tighten architecture/metrics.baseline", out)
        edges = subprocess.run(["python3", "-B", "scripts/arch-edges.py", "--dump"], cwd=self.dir, check=True, capture_output=True, text=True).stdout
        self.put("architecture/back-edges.baseline", edges)
        subprocess.run(["python3", "-B", "scripts/arch-ratchet.py", "--dump-all"], cwd=self.dir, check=True, capture_output=True, text=True)
        self.commit("redump tightened baselines")
        self.assertEqual(self.check()[0], 0, self.check()[1])


if __name__ == "__main__":
    unittest.main()
