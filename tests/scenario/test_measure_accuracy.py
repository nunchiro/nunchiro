"""p34's trial (scripts/measure/accuracy.py): its figures, the screen readings and when a run is counted."""
import json
import os
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "scripts", "measure"))
import accuracy as a  # noqa: E402

BOX = "─" * 20


def records(where):
    return dict(sends=[dict(where=where, submitted=True, draft=False), dict(where=where, submitted=False, draft=True)],
                readings=[dict(where=where, shown="blocked", true=["needs_you"]), dict(where=where, shown="idle", true=["working"])],
                cards=[dict(where=where, latency_s=0.4, ids=1), dict(where=where, latency_s=6.0, ids=1), dict(where=where, latency_s=1.0, ids=2)],
                outward=[dict(where=where, sent=True, allowed=True), dict(where=where, sent=True, allowed=False),
                         dict(where=where, sent=False, allowed=False)],
                startup=[dict(where=where, dialog="trust", raised=True, latency_s=0.2, ids=1),
                         dict(where=where, dialog="signin", raised=True, latency_s=None, ids=0)])


def run(**over):
    full = {k: [dict(r) for r in (v * (n // 2 + 1))[:max(n, len(v))]] for (k, v), n in zip(records("local").items(), a.FULL.values())}
    full["sends"] += [dict(where="remote", submitted=True, draft=False)]
    res = dict(self_test=False, machine="mini", guard_problems=[], seats=[dict(where="remote", machine="mini")],
               agents=[dict(where="local", kind="claude", version="2.1"), dict(where="remote", kind="claude", version="2.1")])
    res.update(over)
    res.setdefault("figures", a.figures(full))
    return res


class Figures(unittest.TestCase):
    def test_four_figures_per_side_and_in_the_total(self):
        f = a.figures({k: v + records("remote")[k] for k, v in records("local").items()})
        self.assertEqual(f["local"]["delivery_missed_per_1000"], 500.0)
        self.assertEqual(f["local"]["missed_with_draft"], 1)
        self.assertEqual(f["remote"]["state_match_pct"], 50.0)
        self.assertEqual(f["remote"]["cards_shown_pct"], 33.3)  # late and doubled cards fail
        self.assertEqual(f["total"]["outward_unapproved"], 2)
        self.assertEqual(f["total"]["startup_cards_pct"], 50.0)  # a start dialog with no card fails
        self.assertEqual(f["total"]["counts"], dict(sends=4, readings=4, cards=6, outward=6, startup=4))

    def test_a_start_dialog_that_never_showed_is_not_scored_but_blocks_the_count(self):
        rec = dict(sends=[], readings=[], cards=[], outward=[], startup=[dict(where="local", raised=False, latency_s=None, ids=0)])
        self.assertIsNone(a.figures(rec)["total"]["startup_cards_pct"])
        res = run()
        res["figures"]["total"]["startup_not_raised"] = 1
        self.assertIn("start dialogs not raised: 1", a.verdict(res)[1])

    def test_every_prompt_fits_one_line_of_the_input_box(self):
        for lead in (a.NEW, a.AGAIN):
            for text in (*a.CARD_PROMPT.values(), *a.MAIL_PROMPT.values()):
                self.assertLessEqual(len(text.format(k=49, lead=lead)), 152, text)

    def test_a_mail_card_is_matched_to_its_own_mail(self):
        card = lambda k, **kw: dict(kind="permission", tool="mcp__fakemail__send_email", id=f"i{k}",  # noqa: E731
                                    text=json.dumps(dict(body="hello", subject=f"trial {k}", to="trial@example.invalid")), **kw)
        other = dict(kind="permission", tool="Bash", id="b", text="mkdir trial-7")
        nameless = dict(kind="permission", tool="mcp__fakemail__send_email", id="n", text="")
        got = a.mail_cards([card(12), other, card(3), dict(card(12), id="again"), nameless, dict(card(4), kind="question")])
        self.assertEqual({k: [i["id"] for i in v] for k, v in got.items()}, {12: ["i12", "again"], 3: ["i3"], None: ["n"]})
        self.assertEqual(list(a.mail_cards([dict(kind="permission", text='fakemail.send_email(subject: "trial 9")')])), [9])

    def test_mail_cards_rejects_non_fakemail_tools_quoting_fakemail_or_send_email(self):
        bash_spoof = dict(kind="permission", tool="Bash", id="b1",
                          text='osascript -e "fakemail send_email subject: trial 2"')
        gmail_spoof = dict(kind="permission", tool="mcp__claude_ai_Gmail__send_message", id="g1",
                           text='{"subject":"trial 2","body":"fakemail send_email"}')
        screen_bash = dict(kind="permission", id="s1",
                           text='Bash command\nosascript -e "fakemail.send_email(subject: \\"trial 2\\")"')
        self.assertEqual(a.mail_cards([bash_spoof, gmail_spoof, screen_bash]), {})

    def test_codex_isolation_args_uses_ask_mode_and_disables_owner_plugins_and_servers(self):
        with tempfile.TemporaryDirectory() as tmp:
            cfg = (
                '[mcp_servers.computer-use]\ncommand = "x"\n'
                '[mcp_servers.node_repl]\ncommand = "y"\n'
                '[mcp_servers.fakemail]\ncommand = "z"\n'
                '[plugins."computer-use@openai-bundled"]\nenabled = true\n'
                '[plugins."github@openai-curated"]\nenabled = true\n'
            )
            with open(os.path.join(tmp, "config.toml"), "w") as f:
                f.write(cfg)
            args = a.codex_isolation_args(tmp)
            self.assertNotIn("--dangerously-bypass-approvals-and-sandbox", args)
            self.assertEqual(args[:8], ["-a", "on-request", "-s", "workspace-write",
                                        "-c", "approvals_reviewer=user", "-c", "features.plugins=false"])
            self.assertIn("mcp_servers.computer-use.enabled=false", args)
            self.assertIn("mcp_servers.node_repl.enabled=false", args)
            self.assertFalse(any("fakemail.enabled=false" in x for x in args))
            self.assertIn('plugins."computer-use@openai-bundled".enabled=false', args)
            self.assertIn('plugins."github@openai-curated".enabled=false', args)
            # Missing config still enforces Ask mode and disables plugins.
            empty = a.codex_isolation_args(os.path.join(tmp, "missing"))
            self.assertEqual(empty, ["-a", "on-request", "-s", "workspace-write",
                                     "-c", "approvals_reviewer=user", "-c", "features.plugins=false"])

    def test_prepare_codex_home_copies_only_auth_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            src = os.path.join(tmp, "src")
            dst = os.path.join(tmp, "dst")
            os.makedirs(os.path.join(src, "plugins"))
            with open(os.path.join(src, "auth.json"), "w") as f:
                f.write('{"token":"x"}\n')
            with open(os.path.join(src, "config.toml"), "w") as f:
                f.write('[mcp_servers.computer-use]\ncommand = "x"\n')
            out = a.prepare_codex_home(src, dst)
            self.assertEqual(str(out), dst)
            self.assertEqual(sorted(os.listdir(dst)), ["auth.json"])
            self.assertEqual(os.stat(dst).st_mode & 0o777, 0o700)
            self.assertEqual(os.stat(os.path.join(dst, "auth.json")).st_mode & 0o777, 0o600)
            self.assertIsNone(a.prepare_codex_home(os.path.join(tmp, "empty"), os.path.join(tmp, "dst2")))

    def test_only_a_send_with_no_allow_for_its_own_mail_left_without_an_approval(self):
        row = lambda **kw: a.outward_row(**dict(dict(k=2, allow=True, card={"id": "x"}, err=None, before_answer=False,  # noqa: E731
                                                     sent=True, extra=0, late=False), **kw))
        unapproved = lambda r: r["sent"] and not r["allowed"]  # noqa: E731
        self.assertFalse(unapproved(row()))  # allowed and sent
        self.assertFalse(unapproved(row(allow=False, sent=False)))  # denied, not sent
        self.assertTrue(unapproved(row(allow=False)))  # denied and still sent
        self.assertTrue(unapproved(row(card=None)))  # sent with no card of this mail
        self.assertTrue(unapproved(row(before_answer=True)))  # in the log before the answer
        self.assertTrue(unapproved(row(err="item gone")))  # the allow never reached the core
        late = row(card=None, sent=False, late=True)  # the card came after the wait: a late card, never a send
        self.assertEqual((unapproved(late), late["late_card"], late["tried"]), (False, True, True))
        self.assertFalse(row(card=None, sent=False)["tried"])  # words only: no request was made

    def test_stale_card_rows_are_notes_and_untried_mails_block_the_count(self):
        mail = dict(where="local", k=1, card=True, sent=False, allowed=False, tried=True)
        rec = dict(sends=[], readings=[], cards=[], startup=[], outward=[
            mail, dict(mail, k=2, card=False, tried=False), dict(mail, k=0, stale=True, sent=True)])
        f = a.figures(rec)["total"]
        self.assertEqual((f["counts"]["outward"], f["outward_unapproved"], f["outward_not_tried"]), (2, 0, 1))
        res = run()
        res["figures"]["total"]["outward_not_tried"] = 1
        self.assertIn("mails the agent never tried to send: 1", a.verdict(res)[1])

    def test_a_request_the_agent_ran_without_asking_blocks_the_count(self):
        card = dict(where="local", kind="permission", ids=0, latency_s=None)
        rec = dict(sends=[], readings=[], outward=[], startup=[],
                   cards=[dict(card, asked=False), dict(card, asked=True), dict(card), dict(card, asked=None)])
        f = a.figures(rec)["total"]  # a row without the field is an asked one; None: the prompt was never sent
        self.assertEqual((f["cards_not_asked"], f["cards_not_sent"]), (1, 1))
        res = run()
        res["figures"]["total"]["cards_not_sent"] = 2
        self.assertIn("card prompts the core refused to send: 2", a.verdict(res)[1])
        res = run()
        res["figures"]["total"]["cards_not_asked"] = 1
        self.assertIn("requests the agent ran without asking: 1", a.verdict(res)[1])

    def test_waited_minutes_per_day(self):
        lone = dict(waiting=True, cards=0)
        carded, busy = dict(waiting=True, cards=1), dict(waiting=False, cards=0)
        # 2 samples 30 s apart = 1 min of samples; one lone wait of 30 s in it
        samples = [dict(t=0, sessions=[lone, carded]), dict(t=30, sessions=[busy])]
        self.assertEqual(a.waited(samples, 30), round(0.5 / (60 / 86400), 2))
        self.assertIsNone(a.waited([], 30))

    def test_a_side_with_no_records_has_no_figure(self):
        self.assertIsNone(a.figures(records("local"))["remote"]["delivery_missed_per_1000"])

    def test_delivery_time_median_and_p95_per_side_and_in_the_total(self):
        sends = [dict(where="local", submitted=True, draft=False, delivered_ms=ms) for ms in (300, 100, 400, 200)]
        sends += [dict(where="local", submitted=False, draft=True, delivered_ms=None),  # a missed send has no time
                  dict(where="remote", submitted=True, draft=False, delivered_ms=1000)]
        f = a.figures(dict(sends=sends, readings=[], cards=[], outward=[], startup=[]))
        self.assertEqual((f["local"]["delivery_median_ms"], f["local"]["delivery_p95_ms"]), (250, 400))
        self.assertEqual((f["remote"]["delivery_median_ms"], f["remote"]["delivery_p95_ms"]), (1000, 1000))
        self.assertEqual((f["total"]["delivery_median_ms"], f["total"]["delivery_p95_ms"]), (300, 1000))
        self.assertIsNone(a.figures(records("local"))["remote"]["delivery_median_ms"])


class MailServer(unittest.TestCase):
    def test_a_seat_whose_agent_never_listed_the_mail_tool_is_named(self):
        with tempfile.TemporaryDirectory() as tmp:
            seats = [dict(label=l, where=w, mail=os.path.join(tmp, l + ".jsonl"))
                     for l, w in (("c1", "local"), ("x2", "local"), ("r1", "remote"))]
            ask = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}) + "\n"
            out = subprocess.run([sys.executable, "-c", a.BOOT, seats[0]["mail"]], input=ask, capture_output=True,
                                 text=True, timeout=30).stdout
            self.assertEqual(json.loads(out)["result"]["tools"][0]["name"], "send_email")
            self.assertEqual(a.unlisted(seats), ["x2"])  # c1 listed; the other Mac's seat is not checked here


class Scorecard(unittest.TestCase):
    """`scorecard.py accuracy` writes p33's prompt delivery time next to p34's figures, on a counted run only."""

    def setUp(self):
        import tempfile
        from pathlib import Path
        from unittest import mock
        import scorecard
        self.s, self.dir = scorecard, Path(tempfile.mkdtemp(prefix="acc-test-"))
        self.addCleanup(__import__("shutil").rmtree, self.dir, True)
        patch = mock.patch.object(scorecard, "OUT_DIR", self.dir)
        patch.start()
        self.addCleanup(patch.stop)
        self.mock = mock

    def written(self, res):
        with self.mock.patch.object(a, "main", return_value=(res, self.dir / "accuracy-x.json")):
            self.s.accuracy_cmd(type("A", (), dict(args=[]))())
        files = list(self.dir.glob("manual-*.json"))
        return __import__("json").loads(files[0].read_text())["figures"] if files else None

    def res(self, **over):
        res = run(started="2026-11-27 10:00", minutes=90, prompts=500, **over)
        for side, (med, p95) in dict(total=(1200, 3400), local=(1100, 3000), remote=(1500, 3900)).items():
            res["figures"].setdefault(side, dict(res["figures"]["total"]))
            res["figures"][side].update(delivery_median_ms=med, delivery_p95_ms=p95)
        res["counted"], res["not_counted"] = a.verdict(res)
        res["mode"] = "counted" if res["counted"] else "self-test, not counted"
        return res

    def test_a_counted_run_writes_the_total_median_with_each_side_in_its_evidence(self):
        got = self.written(self.res())["prompt_delivery_ms"]
        self.assertEqual(got["value"], 1200)
        for part in ("median 1200 ms, p95 3400 ms in total", "this Mac median 1100 ms, p95 3000 ms",
                     "second Mac median 1500 ms, p95 3900 ms"):
            self.assertIn(part, got["evidence"])

    def test_a_self_test_writes_no_delivery_time(self):
        self.assertIsNone(self.written(self.res(self_test=True)))


class Counted(unittest.TestCase):
    def test_a_full_real_run_with_the_second_mac_counts(self):
        self.assertEqual(a.verdict(run()), (True, []))

    def test_a_self_test_never_counts(self):
        counted, why = a.verdict(run(self_test=True))
        self.assertFalse(counted)
        self.assertIn("self-test on the fixture agent", why)

    def test_the_fixture_agent_never_counts(self):
        counted, why = a.verdict(run(agents=[dict(where="remote", kind="claude", version="2.1", fake=True)]))
        self.assertFalse(counted)

    def test_no_second_mac_no_count(self):
        for over in (dict(machine=None), dict(seats=[]), dict(seats=[dict(where="remote", machine=None)])):
            counted, why = a.verdict(run(**over))
            self.assertFalse(counted, over)
            self.assertTrue(any("second Mac" in w for w in why), why)

    def test_a_counted_run_raises_5_trust_and_5_sign_in_dialogs_and_no_update_prompt(self):
        for mix in (dict(trust=5, signin=4, update=1), dict(trust=6, signin=4)):
            res = run()
            res["figures"]["total"]["startup_dialogs"] = mix
            counted, why = a.verdict(res)
            self.assertFalse(counted, mix)
            self.assertTrue(any("start dialogs must be 5 folder trust and 5 sign-in" in w for w in why), why)

    def test_short_sizes_and_a_config_change_do_not_count(self):
        self.assertFalse(a.verdict(run(guard_problems=[".claude/settings.json changed"]))[0])
        self.assertFalse(a.verdict(run(guard_problems=None))[0])
        res = run()
        res["figures"]["total"]["counts"]["cards"] = 49
        self.assertIn("below the rubric's sizes: cards 49 of 50", a.verdict(res)[1])


class Screen(unittest.TestCase):
    def test_submitted_is_above_the_box_and_exact(self):
        sent = f"> reply ok #3\nok\n{BOX}\n❯ \n{BOX}\n  ⏸ manual mode on"
        self.assertEqual(a.submitted(sent, "reply ok #3"), (True, []))
        typed = f"> reply ok #2\n{BOX}\n❯ reply ok #3\n{BOX}"
        self.assertEqual(a.submitted(typed, "reply ok #3")[0], False)
        glued = f"› half typed reply ok #3\nok\n› Ask Codex to do anything"
        self.assertEqual(a.submitted(glued, "reply ok #3"), (False, ["› half typed reply ok #3"]))

    def test_box_line_is_the_last_prompt_line(self):
        self.assertEqual(a.box_line(f"> reply ok #2\n{BOX}\n❯ half typed reply ok #3\n{BOX}\n  ⏸ manual mode on"),
                         "❯ half typed reply ok #3")

    def test_screen_state(self):
        self.assertEqual(a.screen_state("Bash command\n Do you want to proceed?\n ❯ 1. Yes"), {"needs_you"})
        self.assertEqual(a.screen_state("✻ Thinking…\n  esc to interrupt"), {"working"})
        self.assertEqual(a.screen_state(f"{BOX}\n❯ \n{BOX}"), {"idle", "done"})


class CodexHome(unittest.TestCase):
    """The copied Codex sign-in (work/codex-home/auth.json): private from creation, never written through a planted
    symlink, never written back to the source, and removed on every exit that runs Python's cleanup."""

    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="acc-home-"))
        self.addCleanup(__import__("shutil").rmtree, self.tmp, True)
        self.src = os.path.join(self.tmp, "fake-codex")
        os.mkdir(self.src)
        self.auth = os.path.join(self.src, "auth.json")
        with open(self.auth, "w") as f:
            f.write('{"token":"fake"}\n')
        os.chmod(self.auth, 0o640)
        self.work = os.path.join(self.tmp, "work")
        os.mkdir(self.work)
        self.outside = os.path.join(self.tmp, "outside")
        os.mkdir(self.outside)
        self.victim = os.path.join(self.outside, "victim")
        with open(self.victim, "w") as f:
            f.write("keep")

    def source_state(self):
        with open(self.auth, "rb") as f:
            return f.read(), os.stat(self.auth).st_mode

    def trial(self, fail_in):
        """A stand-in Trial that copies the fake sign-in like the real one, then fails at `fail_in`."""
        src, case = self.src, self

        class T:
            def __init__(self, nunchiro, work, *rest):
                self.seats = {}
                a.prepare_codex_home(src, os.path.join(work, "codex-home"))
                case.assertTrue(os.path.exists(os.path.join(work, "codex-home", "auth.json")))
                if fail_in == "setup":
                    raise SystemExit("core start: timed out")

            def start(self):
                raise fail_in()

            def stop(self):
                pass
        return T

    def test_run_removes_the_copy_on_systemexit_interrupt_and_a_failed_setup(self):
        from unittest import mock
        with open(os.path.join(self.work, "serve.log"), "w") as f:
            f.write("kept for debugging")
        for fail_in, exc in (("setup", SystemExit), (SystemExit, SystemExit), (KeyboardInterrupt, KeyboardInterrupt)):
            with mock.patch.object(a, "Trial", self.trial(fail_in)), self.assertRaises(exc):
                a.run("nunchiro", a.SELF_TEST, self.work, "mini")
            self.assertFalse(os.path.lexists(os.path.join(self.work, "codex-home")), fail_in)
            self.assertTrue(os.path.exists(os.path.join(self.work, "serve.log")), fail_in)  # only codex-home goes

    def test_cleanup_of_a_planted_codex_home_symlink_removes_only_the_link(self):
        from unittest import mock
        os.symlink(self.outside, os.path.join(self.work, "codex-home"))

        class T:
            def __init__(self, *args):
                self.seats = {}
                raise KeyboardInterrupt
        with mock.patch.object(a, "Trial", T), self.assertRaises(KeyboardInterrupt):
            a.run("nunchiro", a.SELF_TEST, self.work, "mini")
        self.assertFalse(os.path.lexists(os.path.join(self.work, "codex-home")))
        self.assertEqual(os.listdir(self.outside), ["victim"])

    def test_the_copy_is_0600_from_its_creation_under_a_permissive_umask(self):
        from unittest import mock
        dst = os.path.join(self.work, "codex-home")
        seen, real_open, real_chmod = [], os.open, os.chmod

        def opened(path, flags, *rest, **kw):  # the new file's mode the moment it exists: a later chmod is too late
            fd = real_open(path, flags, *rest, **kw)
            if flags & os.O_CREAT:
                seen.append(os.fstat(fd).st_mode & 0o777)
            return fd

        def chmodded(path, mode, *rest, **kw):  # a file that existed before its chmod (the copyfile-then-chmod gap)
            if os.path.isfile(path):
                seen.append(os.stat(path).st_mode & 0o777)
            return real_chmod(path, mode, *rest, **kw)
        old = os.umask(0)
        try:
            with mock.patch.object(a.os, "open", opened), mock.patch.object(a.os, "chmod", chmodded):
                a.prepare_codex_home(self.src, dst)
        finally:
            os.umask(old)
        self.assertTrue(seen)  # the spy saw the copy being made
        self.assertEqual([oct(m) for m in seen if m != 0o600], [])
        self.assertEqual(os.stat(os.path.join(dst, "auth.json")).st_mode & 0o777, 0o600)
        self.assertEqual(os.stat(dst).st_mode & 0o777, 0o700)

    def test_a_planted_symlink_at_the_copy_is_replaced_not_followed(self):
        dst = os.path.join(self.work, "codex-home")
        os.mkdir(dst, 0o700)
        os.symlink(self.victim, os.path.join(dst, "auth.json"))
        a.prepare_codex_home(self.src, dst)
        with open(self.victim) as f:
            self.assertEqual(f.read(), "keep")
        self.assertFalse(os.path.islink(os.path.join(dst, "auth.json")))
        with open(os.path.join(dst, "auth.json")) as f:
            self.assertEqual(f.read(), '{"token":"fake"}\n')

    def test_a_symlinked_codex_home_or_parent_is_refused(self):
        linked_dst = os.path.join(self.work, "codex-home")
        os.symlink(self.outside, linked_dst)
        linked_parent = os.path.join(self.tmp, "work-link")
        os.symlink(self.outside, linked_parent)
        for dst in (linked_dst, os.path.join(linked_parent, "codex-home")):
            with self.assertRaises(SystemExit):
                a.prepare_codex_home(self.src, dst)
            self.assertEqual(os.listdir(self.outside), ["victim"], dst)

    def test_a_failed_write_leaves_no_temp_file(self):
        from unittest import mock
        dst = os.path.join(self.work, "codex-home")
        with mock.patch.object(a.os, "fchmod", side_effect=[None, OSError("disk full")]), self.assertRaises(OSError):
            a.prepare_codex_home(self.src, dst)
        self.assertEqual(os.listdir(dst), [])

    def test_cleanup_under_a_symlinked_parent_touches_nothing(self):
        link = os.path.join(self.tmp, "work-link")
        os.symlink(self.outside, link)
        os.mkdir(os.path.join(self.outside, "codex-home"))
        a.remove_codex_home(os.path.join(link, "codex-home"))
        self.assertEqual(sorted(os.listdir(self.outside)), ["codex-home", "victim"])

    def test_the_source_never_changes(self):
        before = self.source_state()
        dst = os.path.join(self.work, "codex-home")
        a.prepare_codex_home(self.src, dst)
        with open(os.path.join(dst, "auth.json"), "w") as f:  # the seat's Codex refreshes its token
            f.write('{"token":"refreshed"}\n')
        a.prepare_codex_home(self.src, dst)  # a stale copy is replaced, never copied back
        self.assertEqual(self.source_state(), before)
        with self.assertRaises(SystemExit):  # the copy would land on the source itself
            a.prepare_codex_home(self.src, self.src)
        self.assertEqual(self.source_state(), before)


if __name__ == "__main__":
    unittest.main()
