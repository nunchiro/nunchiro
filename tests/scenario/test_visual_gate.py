"""Unit and CLI tests for scripts/visual-gate.mjs (mechanical visual gate harness)."""
import json
import os
import re
import subprocess
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
SCRIPT = os.path.join(ROOT, "scripts", "visual-gate.mjs")


def run_node_eval(js_code, env=None):
    merged_env = {**os.environ, **(env or {})}
    return subprocess.run(
        ["node", "--input-type=module", "-e", js_code],
        cwd=ROOT,
        capture_output=True,
        text=True,
        env=merged_env,
        timeout=30,
    )


def run_cli(*args, env=None):
    merged_env = {**os.environ, **(env or {})}
    return subprocess.run(
        ["node", SCRIPT, *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        env=merged_env,
        timeout=30,
    )


def valid_snapshot(theme="stone-light", fixture="clean", screen="main"):
    if theme in ("warm-charcoal", "dark"):
        surfaces = {
            "page": "#171615",
            "panel": "#1e1c1b",
            "raised": "#282624",
            "text": "#ece9e3",
            "muted": "#b2aea7",
        }
    else:
        surfaces = {
            "page": "#f1f2f0",
            "panel": "#fafbf9",
            "raised": "#ffffff",
            "text": "#23272b",
            "muted": "#51585d",
        }
    return {
        "screen": screen,
        "theme": theme,
        "fixture": fixture,
        "viewport": {"width": 1440, "height": 900, "deviceScaleFactor": 2},
        "surfaces": surfaces,
        "overflow": {"scrollWidth": 1440, "clientWidth": 1440, "containers": []},
        "clipping": [],
        "fixedLeaks": [],
        "hitTargets": [
            {"selector": "button.send", "width": 32, "height": 32},
            {"selector": "button.mode-chip", "width": 84, "height": 24},
        ],
        "landmarks": [
            {
                "name": "composer",
                "selector": ".composer",
                "fontSize": 15,
                "lineHeight": 24,
                "paddingTop": 12,
                "paddingRight": 14,
                "paddingBottom": 12,
                "paddingLeft": 14,
                "borderTopWidth": 1,
                "borderRightWidth": 1,
                "borderBottomWidth": 1,
                "borderLeftWidth": 1,
                "x": 280,
                "y": 780,
                "width": 880,
                "height": 96,
                "backgroundColor": surfaces["raised"],
                "color": surfaces["text"],
                "borderColor": "#e2e4e1" if theme == "stone-light" else "#2f2c2a",
            }
        ],
    }


class VisualGateMetricsTest(unittest.TestCase):
    def test_tier_inversion_flags_fail_in_light_and_dark(self):
        light_bad = valid_snapshot(theme="stone-light")
        # Light composer (--raised) darker than --panel: classic tier inversion
        light_bad["surfaces"]["raised"] = "#e6e7e4"
        dark_bad = valid_snapshot(theme="warm-charcoal")
        dark_bad["surfaces"]["raised"] = "#121110"
        light_flat = valid_snapshot(theme="stone-light")
        light_flat["surfaces"]["raised"] = light_flat["surfaces"]["panel"]
        light_ok = valid_snapshot(theme="stone-light")
        dark_ok = valid_snapshot(theme="warm-charcoal")

        payload = json.dumps({
            "light_bad": light_bad,
            "dark_bad": dark_bad,
            "light_flat": light_flat,
            "light_ok": light_ok,
            "dark_ok": dark_ok,
        })
        js = f"""
import {{ extractMetrics, diffMetrics }} from './scripts/visual-gate.mjs';
const data = {payload};
const out = {{
  lightBad: diffMetrics(extractMetrics(data.light_bad), null),
  darkBad: diffMetrics(extractMetrics(data.dark_bad), null),
  lightFlat: diffMetrics(extractMetrics(data.light_flat), null),
  lightOk: diffMetrics(extractMetrics(data.light_ok), null),
  darkOk: diffMetrics(extractMetrics(data.dark_ok), null),
}};
console.log(JSON.stringify(out));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)

        self.assertEqual(res["lightBad"]["surfaces"]["status"], "FAIL")
        self.assertTrue(res["lightBad"]["surfaces"]["inverted"])
        self.assertEqual(res["lightBad"]["verdict"], "FAIL")
        self.assertGreater(res["lightBad"]["fixNowCount"], 0)

        self.assertEqual(res["darkBad"]["surfaces"]["status"], "FAIL")
        self.assertTrue(res["darkBad"]["surfaces"]["inverted"])
        self.assertEqual(res["darkBad"]["verdict"], "FAIL")

        self.assertIn(res["lightFlat"]["surfaces"]["status"], ("WARN", "FAIL"))
        self.assertFalse(res["lightFlat"]["surfaces"]["orderValid"])

        self.assertEqual(res["lightOk"]["surfaces"]["status"], "PASS")
        self.assertTrue(res["lightOk"]["surfaces"]["orderValid"])
        self.assertEqual(res["lightOk"]["verdict"], "PASS")

        self.assertEqual(res["darkOk"]["surfaces"]["status"], "PASS")
        self.assertTrue(res["darkOk"]["surfaces"]["orderValid"])
        self.assertEqual(res["darkOk"]["verdict"], "PASS")

    def test_horizontal_overflow_and_inner_box_clipping_flag_fail(self):
        snap = valid_snapshot(theme="warm-charcoal", fixture="stress")
        snap["overflow"] = {
            "scrollWidth": 1446,
            "clientWidth": 1440,
            "containers": [
                {"selector": ".session-rail", "scrollWidth": 268, "clientWidth": 256}
            ],
        }
        snap["clipping"] = [
            {
                "ancestor": ".toolbar-wrap",
                "child": "button.send",
                "innerTop": 100,
                "innerBottom": 140,
                "innerLeft": 20,
                "innerRight": 400,
                "top": 97,
                "bottom": 135,
                "left": 30,
                "right": 70,
            }
        ]
        js = f"""
import {{ extractMetrics, diffMetrics }} from './scripts/visual-gate.mjs';
const res = diffMetrics(extractMetrics({json.dumps(snap)}), null);
console.log(JSON.stringify(res));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)

        self.assertEqual(res["verdict"], "FAIL")
        self.assertEqual(res["overflow"]["status"], "FAIL")
        self.assertGreaterEqual(len(res["overflow"]["violations"]), 1)
        self.assertEqual(res["clipping"]["status"], "FAIL")
        self.assertEqual(len(res["clipping"]["violations"]), 1)
        self.assertEqual(res["clipping"]["violations"][0]["child"], "button.send")
        self.assertGreaterEqual(res["clipping"]["violations"][0]["clippedTopPx"], 3)

    def test_fixed_position_leak_inside_popover_flags_fail(self):
        snap = valid_snapshot(theme="stone-light")
        snap["fixedLeaks"] = [
            {
                "container": "[role='menu'].context-menu",
                "element": ".menu-backdrop",
                "position": "fixed",
            }
        ]
        js = f"""
import {{ extractMetrics, diffMetrics }} from './scripts/visual-gate.mjs';
const res = diffMetrics(extractMetrics({json.dumps(snap)}), null);
console.log(JSON.stringify(res));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)

        self.assertEqual(res["verdict"], "FAIL")
        self.assertEqual(res["fixedLeaks"]["status"], "FAIL")
        self.assertEqual(len(res["fixedLeaks"]["violations"]), 1)
        categories = {f["category"] for f in res["findings"]}
        self.assertIn("fixed-position-leak", categories)

    def test_hit_targets_and_landmark_deltas_over_2px_flag_fail(self):
        baseline = valid_snapshot(theme="stone-light", fixture="mockup")
        target = valid_snapshot(theme="stone-light", fixture="clean")
        target["hitTargets"].append({"selector": "button.tiny-close", "width": 18, "height": 18})
        # Exceed 2px tolerance on fontSize (+3px) and y alignment (+4px); keep padding within 2px
        target["landmarks"][0]["fontSize"] = 18
        target["landmarks"][0]["y"] = 784
        target["landmarks"][0]["paddingTop"] = 13

        js = f"""
import {{ extractMetrics, diffMetrics, formatMarkdownSummary }} from './scripts/visual-gate.mjs';
const res = diffMetrics(extractMetrics({json.dumps(target)}), extractMetrics({json.dumps(baseline)}));
const md = formatMarkdownSummary({{ wave: 'smoke', results: [res] }});
console.log(JSON.stringify({{ res, md }}));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        out = json.loads(r.stdout)
        res = out["res"]
        md = out["md"]

        self.assertEqual(res["verdict"], "FAIL")
        self.assertEqual(res["hitTargets"]["status"], "FAIL")
        self.assertEqual(res["hitTargets"]["violations"][0]["selector"], "button.tiny-close")
        self.assertEqual(res["landmarks"][0]["status"], "FAIL")
        delta_map = {d["property"]: d for d in res["landmarks"][0]["deltas"]}
        self.assertEqual(delta_map["fontSize"]["status"], "FAIL")
        self.assertEqual(delta_map["y"]["status"], "FAIL")
        self.assertEqual(delta_map["paddingTop"]["status"], "PASS")
        self.assertIn("FIX_NOW", md)
        self.assertIn("| composer", md)


class VisualGateBoardAndCliTest(unittest.TestCase):
    def test_generate_board_has_3_panels_relative_links_no_cdn_and_xss_escaping(self):
        baseline = valid_snapshot(theme="warm-charcoal", fixture="mockup")
        clean = valid_snapshot(theme="warm-charcoal", fixture="clean")
        stress = valid_snapshot(theme="warm-charcoal", fixture="stress")
        stress["landmarks"][0]["selector"] = '.composer"><script>alert(1)</script>'
        stress["landmarks"][0]["backgroundColor"] = "red; background-image: url(https://evil.example/x.png)"

        report_input = {
            "wave": 'wave-<script>alert("xss")</script>',
            "themes": ["warm-charcoal"],
            "fixtures": ["clean", "stress"],
            "screens": [
                {
                    "screen": "chat-<img src=x onerror=alert(1)>",
                    "theme": "warm-charcoal",
                    "images": {
                        "mockup": "chat-warm-charcoal-mockup.png",
                        "clean": "chat-warm-charcoal-clean.png",
                        "stress": "chat-warm-charcoal-stress.png",
                    },
                    "baseline": baseline,
                    "clean": clean,
                    "stress": stress,
                }
            ],
        }
        js = f"""
import {{ extractMetrics, diffMetrics, generateBoard }} from './scripts/visual-gate.mjs';
const cfg = {json.dumps(report_input)};
const s = cfg.screens[0];
const cleanDiff = diffMetrics(extractMetrics(s.clean), extractMetrics(s.baseline));
const stressDiff = diffMetrics(extractMetrics(s.stress), extractMetrics(s.baseline));
const html = generateBoard({{
  wave: cfg.wave,
  panels: [{{
    screen: s.screen,
    theme: s.theme,
    images: s.images,
    clean: cleanDiff,
    stress: stressDiff,
  }}],
}});
console.log(html);
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        html = r.stdout

        self.assertIn("<!DOCTYPE html>", html)
        # All 3 panel headings present
        self.assertIn("Locked Mockup", html)
        self.assertIn("Fixture A (Clean Mirror)", html)
        self.assertIn("Fixture B (Korean 54-Session Stress)", html)
        # Relative PNG links
        self.assertIn('src="chat-warm-charcoal-mockup.png"', html)
        self.assertIn('src="chat-warm-charcoal-clean.png"', html)
        self.assertIn('src="chat-warm-charcoal-stress.png"', html)
        # CSS color injection neutralized in inline style attribute
        self.assertIn('style="background:transparent"', html)
        self.assertNotIn("background:red;", html)
        # Zero external CDN URLs in any tag attribute (src, href, style) or stylesheet
        self.assertIsNone(re.search(r'(?:src|href|style)\s*=\s*"[^"]*https?://', html, re.I))
        self.assertNotIn("<link ", html.lower())
        # XSS-safe escaping: no injected script tags or raw onerror attributes
        self.assertNotIn('<script>alert("xss")</script>', html)
        self.assertNotIn("<script>alert(1)</script>", html)
        self.assertNotIn("<img src=x onerror=alert(1)>", html)
        self.assertIn("&lt;script&gt;", html)
        # Dark/light viewer toggle present
        self.assertIn("data-viewer-theme", html)

    def test_generate_board_strips_external_and_traversal_image_paths(self):
        js = """
import { generateBoard } from './scripts/visual-gate.mjs';
const html = generateBoard({
  wave: 'clean-board',
  panels: [{
    screen: 'main',
    theme: 'stone-light',
    images: {
      mockup: 'https://cdn.example.com/evil.png',
      clean: '../escape.png',
      stress: 'main-stone-light-stress.png',
    },
    clean: null,
    stress: null,
  }],
});
console.log(html);
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        html = r.stdout
        self.assertIsNone(re.search(r"https?://", html), "Board must not embed external URLs")
        self.assertNotIn("../escape.png", html)
        self.assertIn('src="main-stone-light-stress.png"', html)

    def test_cli_help_exits_zero_and_documents_flags(self):
        r = run_cli("--help")
        self.assertEqual(r.returncode, 0, r.stderr)
        for flag in ("--out", "--wave", "--mockup", "--live-url", "--board-only", "--themes", "--fixtures", "--help"):
            self.assertIn(flag, r.stdout)

    def test_live_nunchiro_home_guard_fails_closed(self):
        with tempfile.TemporaryDirectory() as fake_home, tempfile.TemporaryDirectory() as out_dir:
            live_home = os.path.join(fake_home, ".nunchiro")
            os.makedirs(live_home, exist_ok=True)
            nested = os.path.join(live_home, "work")
            os.makedirs(nested, exist_ok=True)

            for bad_home in (live_home, nested):
                r = run_cli(
                    "--board-only",
                    "--wave", "guard-check",
                    "--out", os.path.join(out_dir, "blocked"),
                    env={"HOME": fake_home, "NUNCHIRO_HOME": bad_home},
                )
                self.assertNotEqual(r.returncode, 0, f"Expected live home guard failure for {bad_home}")
                self.assertIn(".nunchiro", r.stderr)
                self.assertFalse(os.path.exists(os.path.join(out_dir, "blocked")))

    def test_cli_board_only_smoke_end_to_end(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake_home = os.path.join(tmp, "home")
            isolated_nh = os.path.join(tmp, "isolated-nh")
            out_dir = os.path.join(tmp, "out")
            os.makedirs(fake_home, exist_ok=True)
            os.makedirs(isolated_nh, exist_ok=True)
            os.makedirs(out_dir, exist_ok=True)

            # Minimal 1x1 transparent PNG bytes for relative image checks
            png_bytes = bytes.fromhex(
                "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c489"
                "0000000a49444154789c63000100000500010d0a2db40000000049454e44ae426082"
            )
            for theme in ("warm-charcoal", "stone-light"):
                for kind in ("mockup", "clean", "stress"):
                    with open(os.path.join(out_dir, f"main-{theme}-{kind}.png"), "wb") as f:
                        f.write(png_bytes)

            seed_metrics = {
                "wave": "smoke",
                "entries": [
                    {
                        "screen": "main",
                        "theme": theme,
                        "images": {
                            "mockup": f"main-{theme}-mockup.png",
                            "clean": f"main-{theme}-clean.png",
                            "stress": f"main-{theme}-stress.png",
                        },
                        "baseline": valid_snapshot(theme=theme, fixture="mockup"),
                        "clean": valid_snapshot(theme=theme, fixture="clean"),
                        "stress": valid_snapshot(theme=theme, fixture="stress"),
                    }
                    for theme in ("warm-charcoal", "stone-light")
                ],
            }
            metrics_in = os.path.join(out_dir, "raw-metrics.json")
            with open(metrics_in, "w") as f:
                json.dump(seed_metrics, f)

            r = run_cli(
                "--board-only",
                "--wave", "smoke",
                "--out", out_dir,
                "--metrics", metrics_in,
                "--themes", "warm-charcoal,stone-light",
                "--fixtures", "clean,stress",
                env={"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh},
            )
            self.assertEqual(r.returncode, 0, r.stderr)

            board_html_path = os.path.join(out_dir, "smoke.html")
            out_metrics_path = os.path.join(out_dir, "metrics.json")
            summary_md_path = os.path.join(out_dir, "smoke-summary.md")
            self.assertTrue(os.path.isfile(board_html_path))
            self.assertTrue(os.path.isfile(out_metrics_path))
            self.assertTrue(os.path.isfile(summary_md_path))

            with open(board_html_path) as f:
                html = f.read()
            self.assertIn("main-warm-charcoal-mockup.png", html)
            self.assertIn("main-stone-light-stress.png", html)
            self.assertIsNone(re.search(r"https?://", html))

            with open(out_metrics_path) as f:
                written_metrics = json.load(f)
            self.assertEqual(written_metrics["verdict"], "PASS")
            self.assertEqual(written_metrics["fixNowCount"], 0)
            self.assertEqual(len(written_metrics["panels"]), 2)

            with open(summary_md_path) as f:
                md = f.read()
            self.assertIn("PASS", md)
            self.assertIn("warm-charcoal", md)
            self.assertIn("stone-light", md)

            # Verify --strict exits 1 when mechanical failures are present
            bad_snap = valid_snapshot(theme="stone-light", fixture="stress")
            bad_snap["overflow"] = {"scrollWidth": 1445, "clientWidth": 1440, "containers": []}
            bad_metrics_in = os.path.join(out_dir, "bad-metrics.json")
            with open(bad_metrics_in, "w") as f:
                json.dump(
                    {
                        "wave": "strict-fail",
                        "entries": [
                            {
                                "screen": "main",
                                "theme": "stone-light",
                                "images": {},
                                "baseline": valid_snapshot(theme="stone-light", fixture="mockup"),
                                "clean": valid_snapshot(theme="stone-light", fixture="clean"),
                                "stress": bad_snap,
                            }
                        ],
                    },
                    f,
                )
            r_strict = run_cli(
                "--board-only",
                "--strict",
                "--wave", "strict-fail",
                "--out", out_dir,
                "--metrics", bad_metrics_in,
                env={"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh},
            )
            self.assertEqual(r_strict.returncode, 1)
            self.assertIn("FAIL", r_strict.stdout)


if __name__ == "__main__":
    unittest.main()
