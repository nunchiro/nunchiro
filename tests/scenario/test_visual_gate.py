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

    def test_m1_board_only_rerun_preserves_baseline_diff_fail(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake_home = os.path.join(tmp, "home")
            isolated_nh = os.path.join(tmp, "isolated-nh")
            out_dir = os.path.join(tmp, "out")
            os.makedirs(fake_home, exist_ok=True)
            os.makedirs(isolated_nh, exist_ok=True)
            os.makedirs(out_dir, exist_ok=True)

            bad_base = valid_snapshot(theme="stone-light", fixture="mockup")
            bad_base["surfaces"]["raised"] = "#e6e7e4"  # tier inversion
            metrics_in = os.path.join(out_dir, "seed.json")
            with open(metrics_in, "w") as f:
                json.dump(
                    {
                        "wave": "m1-rerun",
                        "entries": [
                            {
                                "screen": "main",
                                "theme": "stone-light",
                                "images": {},
                                "baseline": bad_base,
                                "clean": None,
                                "stress": None,
                            }
                        ],
                    },
                    f,
                )

            env = {"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh}
            r1 = run_cli(
                "--board-only", "--strict",
                "--wave", "m1-rerun",
                "--out", out_dir,
                "--metrics", metrics_in,
                env=env,
            )
            self.assertEqual(r1.returncode, 1, f"Run 1 expected exit 1: {r1.stdout} {r1.stderr}")
            self.assertIn("fixNow=", r1.stdout)

            # Second run reads back the panels-format metrics.json written to out_dir
            r2 = run_cli(
                "--board-only", "--strict",
                "--wave", "m1-rerun",
                "--out", out_dir,
                env=env,
            )
            self.assertEqual(r2.returncode, 1, f"Run 2 expected exit 1: {r2.stdout} {r2.stderr}")
            with open(os.path.join(out_dir, "metrics.json")) as f:
                m2 = json.load(f)
            self.assertGreaterEqual(m2["fixNowCount"], 1)
            self.assertEqual(m2["verdict"], "FAIL")

    def test_m2_scrollable_tree_no_vertical_clip_fail_but_catches_hidden_axes(self):
        js = """
import { collectDomMetrics, extractMetrics, diffMetrics } from './scripts/visual-gate.mjs';

function makeEl(tag, cls, style, rect, children = []) {
  return {
    tagName: tag.toUpperCase(),
    id: '',
    className: cls,
    style: {},
    _style: style,
    _rect: rect,
    _children: children,
    clientWidth: rect.width,
    scrollWidth: rect.width,
    getAttribute() { return null; },
    getBoundingClientRect() { return this._rect; },
    querySelectorAll(sel) {
      if (sel.includes('button')) return this._children;
      return [];
    },
    remove() {},
  };
}

// 54 vertically overflowing session buttons inside aside.tree (overflow-y: auto; overflow-x: hidden)
const treeItems = [];
for (let i = 0; i < 54; i++) {
  treeItems.push(makeEl(
    'button', 'tree-item',
    { display: 'block', visibility: 'visible' },
    { top: 100 + i * 32, bottom: 130 + i * 32, left: 10, right: 230, width: 220, height: 30, x: 10, y: 100 + i * 32 },
  ));
}
const tree = makeEl(
  'aside', 'tree',
  {
    display: 'block', visibility: 'visible',
    overflow: 'hidden auto', overflowX: 'hidden', overflowY: 'auto',
    borderTopWidth: '0px', borderBottomWidth: '0px', borderLeftWidth: '0px', borderRightWidth: '0px',
  },
  { top: 100, bottom: 500, left: 0, right: 240, width: 240, height: 400, x: 0, y: 100 },
  treeItems,
);

// Horizontal overflow child inside tree (overflow-x: hidden) MUST be caught
const horizClipChild = makeEl(
  'button', 'wide-btn',
  { display: 'block', visibility: 'visible' },
  { top: 110, bottom: 140, left: 10, right: 260, width: 250, height: 30, x: 10, y: 110 },
);
const treeWithHorizClip = makeEl(
  'aside', 'tree-x',
  {
    display: 'block', visibility: 'visible',
    overflow: 'hidden auto', overflowX: 'hidden', overflowY: 'auto',
    borderTopWidth: '0px', borderBottomWidth: '0px', borderLeftWidth: '0px', borderRightWidth: '0px',
  },
  { top: 100, bottom: 500, left: 0, right: 240, width: 240, height: 400, x: 0, y: 100 },
  [horizClipChild],
);

// Vertical clip inside overflow-y: hidden MUST be caught
const vertClipChild = makeEl(
  'button', 'cut-btn',
  { display: 'block', visibility: 'visible' },
  { top: 90, bottom: 120, left: 10, right: 100, width: 90, height: 30, x: 10, y: 90 },
);
const hiddenBox = makeEl(
  'div', 'clipped-bar',
  {
    display: 'block', visibility: 'visible',
    overflow: 'hidden', overflowX: 'visible', overflowY: 'hidden',
    borderTopWidth: '0px', borderBottomWidth: '0px', borderLeftWidth: '0px', borderRightWidth: '0px',
  },
  { top: 100, bottom: 140, left: 0, right: 240, width: 240, height: 40, x: 0, y: 100 },
  [vertClipChild],
);

function runWithElements(ancestors) {
  const all = [...ancestors, ...ancestors.flatMap((a) => a._children)];
  globalThis.window = { innerWidth: 1440, innerHeight: 900, devicePixelRatio: 2 };
  globalThis.matchMedia = () => ({ matches: false });
  globalThis.getComputedStyle = (el) => el._style || {
    display: 'block', visibility: 'visible', backgroundColor: '', getPropertyValue: () => '',
  };
  globalThis.document = {
    documentElement: { scrollWidth: 1440, clientWidth: 1440, _style: { getPropertyValue: () => '' } },
    body: { appendChild() {} },
    createElement() { return { style: {}, remove() {}, _style: { backgroundColor: '' } }; },
    querySelector() { return null; },
    querySelectorAll(sel) {
      if (sel === '*') return all;
      if (sel.includes('button')) return ancestors.flatMap((a) => a._children);
      return [];
    },
  };
  const snap = extractMetrics(collectDomMetrics({ theme: 'stone-light' }));
  snap.surfaces = { page: '#f1f2f0', panel: '#fafbf9', raised: '#ffffff', text: '#23272b', muted: '#51585d' };
  return diffMetrics(snap, null);
}

const out = {
  scrollTreeOnly: runWithElements([tree]),
  horizClip: runWithElements([treeWithHorizClip]),
  vertClipHidden: runWithElements([hiddenBox]),
};
console.log(JSON.stringify(out));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)

        self.assertEqual(res["scrollTreeOnly"]["clipping"]["status"], "PASS")
        self.assertEqual(len(res["scrollTreeOnly"]["clipping"]["violations"]), 0)

        self.assertEqual(res["horizClip"]["clipping"]["status"], "FAIL")
        self.assertEqual(len(res["horizClip"]["clipping"]["violations"]), 1)
        self.assertGreater(res["horizClip"]["clipping"]["violations"][0]["clippedRightPx"], 0)

        self.assertEqual(res["vertClipHidden"]["clipping"]["status"], "FAIL")
        self.assertEqual(len(res["vertClipHidden"]["clipping"]["violations"]), 1)
        self.assertGreater(res["vertClipHidden"]["clipping"]["violations"][0]["clippedTopPx"], 0)

    def test_m3_nunchiro_home_guard_blocks_case_variant_and_overridden_home(self):
        js = """
import os from 'node:os';
import path from 'node:path';
import { assertSafeNunchiroHome } from './scripts/visual-gate.mjs';

const realUserHome = os.userInfo().homedir;
const results = {};

// 1. Overridden HOME=/tmp/iso while NUNCHIRO_HOME points to real userInfo homedir/.nunchiro
try {
  assertSafeNunchiroHome({ HOME: '/tmp/iso', NUNCHIRO_HOME: path.join(realUserHome, '.nunchiro') });
  results.overriddenHome = 'ALLOWED';
} catch (e) {
  results.overriddenHome = 'BLOCKED:' + e.message;
}

// 2. macOS case variant $HOME/.Nunchiro
try {
  assertSafeNunchiroHome({ HOME: realUserHome, NUNCHIRO_HOME: path.join(realUserHome, '.Nunchiro') });
  results.caseVariant = 'ALLOWED';
} catch (e) {
  results.caseVariant = 'BLOCKED:' + e.message;
}

// 3. Tilde expansion ~/.nunchiro
try {
  assertSafeNunchiroHome({ HOME: realUserHome, NUNCHIRO_HOME: '~/.nunchiro/sub' });
  results.tilde = 'ALLOWED';
} catch (e) {
  results.tilde = 'BLOCKED:' + e.message;
}

results.platform = process.platform;
console.log(JSON.stringify(results));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)
        self.assertTrue(res["overriddenHome"].startswith("BLOCKED:"), res)
        self.assertTrue(res["tilde"].startswith("BLOCKED:"), res)
        if res["platform"] == "darwin":
            self.assertTrue(res["caseVariant"].startswith("BLOCKED:"), res)

    def test_m4_board_escapes_crafted_numeric_fields(self):
        js = """
import { generateBoard } from './scripts/visual-gate.mjs';
const craftedDiff = {
  fixture: 'clean',
  verdict: 'FAIL',
  fixNowCount: '<img src=x onerror=alert(1)>',
  warnCount: '<svg onload=alert(3)>',
  surfaces: {
    page: { color: '#171615', luminance: 0.01 },
    panel: { color: '#1e1c1b', luminance: 0.02 },
    raised: { color: '#282624', luminance: 0.03 },
    status: 'PASS',
    reason: 'ok',
  },
  overflow: { scrollWidth: 1440, clientWidth: 1440, overflowPx: 0, status: 'PASS', violations: [] },
  clipping: { status: 'PASS', violations: [] },
  fixedLeaks: { status: 'PASS', violations: [] },
  hitTargets: {
    checked: '<script>alert(4)</script>',
    minPx: '<script>alert(2)</script>',
    status: 'PASS',
    violations: [],
  },
  landmarks: [],
  findings: [],
};
const html = generateBoard({
  wave: 'm4',
  panels: [{ screen: 'main', theme: 'warm-charcoal', images: {}, clean: craftedDiff, stress: null }],
});
console.log(html);
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        html = r.stdout
        self.assertNotIn("<img src=x onerror=alert(1)>", html)
        self.assertNotIn("<script>alert(2)</script>", html)
        self.assertNotIn("<svg onload=alert(3)>", html)
        self.assertNotIn("<script>alert(4)</script>", html)

    def test_s5_sanitize_relative_image_path_strict_allowlist(self):
        js = """
import { sanitizeRelativeImagePath } from './scripts/visual-gate.mjs';
console.log(JSON.stringify({
  ctrl: sanitizeRelativeImagePath('\\x01http://evil.test/x.png'),
  encoded: sanitizeRelativeImagePath('%2e%2e/%2e%2e/secret.png'),
  tabScheme: sanitizeRelativeImagePath('java\\tscript:alert(1).png'),
  validNested: sanitizeRelativeImagePath('sp2g/a-dark.png'),
  dotSeg: sanitizeRelativeImagePath('./a.png'),
}));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)
        self.assertEqual(res["ctrl"], "")
        self.assertEqual(res["encoded"], "")
        self.assertEqual(res["tabScheme"], "")
        self.assertEqual(res["dotSeg"], "")
        self.assertEqual(res["validNested"], "sp2g/a-dark.png")

    def test_s6_empty_board_only_strict_exits_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake_home = os.path.join(tmp, "home")
            isolated_nh = os.path.join(tmp, "isolated-nh")
            out_dir = os.path.join(tmp, "empty-out")
            os.makedirs(fake_home, exist_ok=True)
            os.makedirs(isolated_nh, exist_ok=True)
            os.makedirs(out_dir, exist_ok=True)

            r = run_cli(
                "--board-only", "--strict",
                "--wave", "empty-strict",
                "--out", out_dir,
                env={"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh},
            )
            self.assertEqual(r.returncode, 1, f"Expected exit 1 on empty strict board-only: {r.stdout} {r.stderr}")

    def test_s8_color_parsing_srgb_oklch_and_alpha_compositing(self):
        js = """
import { parseColor, contrastRatio } from './scripts/visual-gate.mjs';
console.log(JSON.stringify({
  srgb: parseColor('color(srgb 0.118 0.11 0.106)'),
  srgbAlpha: parseColor('color(srgb 1 1 1 / 0.1)'),
  oklch: parseColor('oklch(0.6 0.15 50)'),
  lowAlphaContrast: contrastRatio('rgba(255,255,255,0.1)', '#1e1c1b'),
  opaqueContrast: contrastRatio('#ffffff', '#1e1c1b'),
}));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)
        self.assertIsNotNone(res["srgb"])
        self.assertAlmostEqual(res["srgb"]["r"], 30.09, delta=1.0)
        self.assertIsNotNone(res["srgbAlpha"])
        self.assertAlmostEqual(res["srgbAlpha"]["a"], 0.1, delta=0.01)
        self.assertIsNotNone(res["oklch"])
        self.assertLess(res["lowAlphaContrast"], 2.0)
        self.assertGreater(res["opaqueContrast"], 15.0)

    def test_s9_missing_landmark_in_live_screen_flags_fail(self):
        baseline = valid_snapshot(theme="stone-light", fixture="mockup")
        target = valid_snapshot(theme="stone-light", fixture="clean")
        target["landmarks"] = []  # composer landmark missing in live screen
        js = f"""
import {{ extractMetrics, diffMetrics }} from './scripts/visual-gate.mjs';
const res = diffMetrics(extractMetrics({json.dumps(target)}), extractMetrics({json.dumps(baseline)}));
console.log(JSON.stringify(res));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        res = json.loads(r.stdout)
        self.assertEqual(res["verdict"], "FAIL")
        self.assertGreaterEqual(res["fixNowCount"], 1)
        cats = {f["category"] for f in res["findings"]}
        self.assertIn("missing-landmark", cats)

    def test_s11_tool_crash_exits_two_not_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake_home = os.path.join(tmp, "home")
            isolated_nh = os.path.join(tmp, "isolated-nh")
            out_dir = os.path.join(tmp, "out")
            os.makedirs(fake_home, exist_ok=True)
            os.makedirs(isolated_nh, exist_ok=True)
            os.makedirs(out_dir, exist_ok=True)
            bad_json = os.path.join(out_dir, "broken.json")
            with open(bad_json, "w") as f:
                f.write("{not valid json")

            r = run_cli(
                "--board-only", "--strict",
                "--out", out_dir,
                "--metrics", bad_json,
                env={"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh},
            )
            self.assertEqual(r.returncode, 2, f"Expected exit 2 for bad JSON crash, got {r.returncode}: {r.stderr}")

    def test_n12_wave_path_traversal_stays_inside_out(self):
        # 1. Default --out must sanitize --wave so it never escapes .scratch/visual-gates
        js = """
import path from 'node:path';
import { parseArgs } from './scripts/visual-gate.mjs';
const opts = parseArgs(['--wave', '../../../trav', '--screens', '../evil-screen', '--themes', '../evil-theme']);
const base = path.resolve('.scratch/visual-gates');
const resolvedOut = path.resolve(opts.out);
console.log(JSON.stringify({
  out: opts.out,
  insideBase: resolvedOut.startsWith(base + path.sep),
  screens: opts.screens,
  themes: opts.themes,
}));
"""
        r_args = run_node_eval(js)
        self.assertEqual(r_args.returncode, 0, r_args.stderr)
        parsed = json.loads(r_args.stdout)
        self.assertTrue(parsed["insideBase"], f"Default --out escaped .scratch/visual-gates: {parsed}")
        self.assertFalse(any(".." in s or "/" in s for s in parsed["screens"]), parsed["screens"])
        self.assertFalse(any(".." in t or "/" in t for t in parsed["themes"]), parsed["themes"])

        # 2. Explicit --out with traversal --wave must write only inside --out
        with tempfile.TemporaryDirectory() as tmp:
            fake_home = os.path.join(tmp, "home")
            isolated_nh = os.path.join(tmp, "isolated-nh")
            out_dir = os.path.join(tmp, "nested", "out")
            os.makedirs(fake_home, exist_ok=True)
            os.makedirs(isolated_nh, exist_ok=True)
            os.makedirs(out_dir, exist_ok=True)

            r = run_cli(
                "--board-only",
                "--wave", "../../../trav",
                "--out", out_dir,
                env={"HOME": fake_home, "NUNCHIRO_HOME": isolated_nh},
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertFalse(os.path.exists(os.path.join(tmp, "trav.html")))
            self.assertFalse(os.path.exists(os.path.join(tmp, "nested", "trav.html")))
            out_files = os.listdir(out_dir)
            self.assertTrue(any(f.endswith(".html") for f in out_files), out_files)
            self.assertTrue(any(f.endswith("-summary.md") for f in out_files), out_files)

    def test_s7_wcag_exempt_controls_in_hit_target_check(self):
        js = """
import { collectDomMetrics, extractMetrics, diffMetrics } from './scripts/visual-gate.mjs';
function makeCtrl(tag, type, display, width, height) {
  return {
    tagName: tag.toUpperCase(),
    type,
    id: '',
    className: '',
    style: {},
    _style: { display, visibility: 'visible', overflow: 'visible', overflowX: 'visible', overflowY: 'visible' },
    _rect: { top: 0, bottom: height, left: 0, right: width, width, height, x: 0, y: 0 },
    getAttribute(k) { return k === 'type' ? type : null; },
    getBoundingClientRect() { return this._rect; },
    querySelectorAll() { return []; },
    remove() {},
  };
}
const inlineLink = makeCtrl('a', null, 'inline', 40, 16);
const checkbox = makeCtrl('input', 'checkbox', 'inline-block', 14, 14);
const radio = makeCtrl('input', 'radio', 'inline-block', 14, 14);
const tinyBtn = makeCtrl('button', null, 'inline-flex', 18, 18);
const all = [inlineLink, checkbox, radio, tinyBtn];

globalThis.window = { innerWidth: 1440, innerHeight: 900, devicePixelRatio: 2 };
globalThis.matchMedia = () => ({ matches: false });
globalThis.getComputedStyle = (el) => el._style || { display: 'block', visibility: 'visible', backgroundColor: '', getPropertyValue: () => '' };
globalThis.document = {
  documentElement: { scrollWidth: 1440, clientWidth: 1440, _style: { getPropertyValue: () => '' } },
  body: { appendChild() {} },
  createElement() { return { style: {}, remove() {}, _style: { backgroundColor: '' } }; },
  querySelector() { return null; },
  querySelectorAll(sel) {
    if (sel === '*') return all;
    if (sel.includes('button')) return all;
    return [];
  },
};
const snap = extractMetrics(collectDomMetrics({ theme: 'stone-light' }));
snap.surfaces = { page: '#f1f2f0', panel: '#fafbf9', raised: '#ffffff', text: '#23272b', muted: '#51585d' };
const res = diffMetrics(snap, null);
console.log(JSON.stringify(res.hitTargets));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        ht = json.loads(r.stdout)
        # Only tinyBtn should be flagged; inline <a>, checkbox, and radio are WCAG 2.5.8 exempt
        self.assertEqual(ht["checked"], 1, ht)
        self.assertEqual(len(ht["violations"]), 1, ht)
        self.assertEqual(ht["violations"][0]["selector"], "button")

    def test_n13_n14_n16_normal_line_height_unrounded_contrast_and_dynamic_tolerance(self):
        js = """
import { extractMetrics, diffMetrics, formatMarkdownSummary } from './scripts/visual-gate.mjs';
const base = {
  screen: 'main', theme: 'stone-light', fixture: 'mockup',
  surfaces: { page: '#f1f2f0', panel: '#fafbf9', raised: '#ffffff', text: '#23272b', muted: '#51585d' },
  overflow: { scrollWidth: 1440, clientWidth: 1440, containers: [] },
  clipping: [], fixedLeaks: [], hitTargets: [],
  landmarks: [{ name: 'composer', selector: '.composer', fontSize: 15, lineHeight: 'normal' }],
};
const live = {
  ...base, fixture: 'clean',
  landmarks: [{ name: 'composer', selector: '.composer', fontSize: 18, lineHeight: 20 }],
};
const res = diffMetrics(extractMetrics(live), extractMetrics(base), { deltaTolerancePx: 4 });
const md = formatMarkdownSummary({ wave: 'tol', results: [res] });

// Unrounded contrast test: #757575 on #fafbf9 is ~4.496:1 (rounds to 4.50, must still FAIL < 4.5)
const borderline = {
  ...base,
  surfaces: { page: '#f1f2f0', panel: '#fafbf9', raised: '#ffffff', text: '#23272b', muted: '#757575' },
};
const borderRes = diffMetrics(extractMetrics(borderline), null);
console.log(JSON.stringify({ res, md, borderRes }));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        out = json.loads(r.stdout)
        # lineHeight 'normal' on baseline must not emit a bogus 20px FAIL delta
        lh_deltas = [d for d in out["res"]["landmarks"][0]["deltas"] if d["property"] == "lineHeight"]
        self.assertTrue(all(d["status"] == "PASS" and d["deltaPx"] is None for d in lh_deltas), lh_deltas)
        # Dynamic tolerance 4px should appear in markdown instead of hardcoded 2px
        self.assertIn("+/-4px", out["md"])
        self.assertIn("within <= 4px", out["md"])
        # Unrounded contrast < 4.5 must FAIL even when rounded to 4.50
        self.assertEqual(out["borderRes"]["surfaces"]["status"], "FAIL", out["borderRes"]["surfaces"])

    # Shared in-page mock for the three checks below: elements with parents, pseudo styles and closest().
    MOCK_DOM = """
import { collectDomMetrics, extractMetrics, diffMetrics } from './scripts/visual-gate.mjs';
const V = { display: 'block', visibility: 'visible', overflow: 'visible', overflowX: 'visible', overflowY: 'visible', position: 'static' };
const picks = (k, sel) => /^(BUTTON|A|SELECT)$/.test(k.tagName) || (sel.includes('-pill') && k.className.includes('-pill'));
function el(tag, cls, style, rect, opts = {}) {
  const e = {
    tagName: tag.toUpperCase(), id: '', className: cls, style: {}, _style: { ...V, ...style }, _pseudo: opts.pseudo || {},
    _rect: { x: rect.left, y: rect.top, width: rect.right - rect.left, height: rect.bottom - rect.top, ...rect },
    _kids: [], parentElement: null, _role: opts.role || null, open: !!opts.open,
    clientWidth: opts.clientWidth ?? (rect.right - rect.left), scrollWidth: opts.scrollWidth ?? (rect.right - rect.left),
    getAttribute(k) { return k === 'role' ? this._role : null; },
    getBoundingClientRect() { return this._rect; },
    closest(sel) { for (let p = this; p; p = p.parentElement) if (sel === '[role="separator"]' && p._role === 'separator') return p; return null; },
    querySelectorAll(sel) { const all = []; const walk = (n) => n._kids.forEach((k) => { all.push(k); walk(k); }); walk(this); return sel === '*' ? all : all.filter((k) => picks(k, sel)); },
    remove() {},
  };
  (opts.kids || []).forEach((k) => { k.parentElement = e; e._kids.push(k); });
  return e;
}
function run(roots, overflowRoots = []) {
  const all = []; const walk = (n) => { all.push(n); n._kids.forEach(walk); }; roots.forEach(walk);
  globalThis.window = { innerWidth: 1440, innerHeight: 900, devicePixelRatio: 2 };
  globalThis.matchMedia = () => ({ matches: false });
  globalThis.getComputedStyle = (e, pseudo) => (pseudo ? (e._pseudo && e._pseudo[pseudo]) || { content: 'none' } : e._style || { ...V, backgroundColor: '', getPropertyValue: () => '' });
  globalThis.document = {
    documentElement: { scrollWidth: 1440, clientWidth: 1440, _style: { getPropertyValue: () => '' } },
    body: { appendChild() {} },
    createElement() { return { style: {}, remove() {}, _style: { backgroundColor: '' } }; },
    querySelector() { return null; },
    querySelectorAll(sel) {
      if (sel === '*') return all;
      if (sel === 'aside') return overflowRoots;
      if (sel.includes('button')) return all.filter((k) => picks(k, sel));
      return [];
    },
  };
  const snap = extractMetrics(collectDomMetrics({ theme: 'stone-light' }));
  snap.surfaces = { page: '#f1f2f0', panel: '#fafbf9', raised: '#ffffff', text: '#23272b', muted: '#51585d' };
  return diffMetrics(snap, null);
}
"""

    def test_hit_target_counts_a_positioned_pseudo_hit_box(self):
        js = self.MOCK_DOM + """
const r = { top: 0, left: 0, bottom: 18, right: 18 };
const padded = el('button', 'hb', { position: 'relative' }, r, { pseudo: { '::after': { position: 'absolute', content: '""', width: '24px', height: '24px' } } });
const bare = el('button', 'bare', { position: 'relative' }, r);
const unanchored = el('button', 'loose', { position: 'static' }, r, { pseudo: { '::after': { position: 'absolute', content: '""', width: '400px', height: '400px' } } });
const res = run([padded, bare, unanchored]);
console.log(JSON.stringify(res.hitTargets.violations.map((v) => v.selector)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(sorted(json.loads(r.stdout)), ["button.bare", "button.loose"])

    def test_clipping_skips_rows_scrolled_inside_a_scroller_but_not_real_clips(self):
        js = self.MOCK_DOM + """
const row = el('button', 'row', {}, { top: 1200, left: 10, bottom: 1234, right: 230 });
const tree = el('div', 'tree', { overflowX: 'hidden', overflowY: 'auto' }, { top: 100, left: 0, bottom: 800, right: 240 }, { kids: [row] });
const cut = el('button', 'cut', {}, { top: 880, left: 300, bottom: 920, right: 400 });
const html = el('html', '', { overflow: 'hidden', overflowX: 'hidden', overflowY: 'hidden' }, { top: 0, left: 0, bottom: 900, right: 1440 }, { kids: [tree, cut] });
const res = run([html]);
console.log(JSON.stringify(res.clipping.violations.map((v) => v.child)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout), ["button.cut"])

    def test_overflow_ignores_a_separator_handle_overhang_only(self):
        js = self.MOCK_DOM + """
const handle = el('div', 'sdiv', { position: 'absolute' }, { top: 0, left: 298, bottom: 900, right: 306 }, { role: 'separator' });
const side = el('aside', 'sbar', {}, { top: 0, left: 49, bottom: 900, right: 298 }, { kids: [handle], clientWidth: 249, scrollWidth: 257 });
const wide = el('div', 'wide', {}, { top: 0, left: 49, bottom: 20, right: 320 });
const side2 = el('aside', 'sbar2', {}, { top: 0, left: 49, bottom: 900, right: 298 }, { kids: [wide], clientWidth: 249, scrollWidth: 271 });
const res = run([side, side2], [side, side2]);
console.log(JSON.stringify(res.overflow.violations.map((v) => v.selector)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout), ["aside.sbar2"])

    def _hit_violations(self, ctrl_style, pseudo_style, width=18, height=18):
        js = self.MOCK_DOM + """
const ctrl = el('button', 'x', { position: 'relative', ...%s }, { top: 0, left: 0, bottom: %d, right: %d },
  { pseudo: { '::after': { position: 'absolute', content: '""', width: '24px', height: '24px', ...%s } } });
console.log(JSON.stringify(run([ctrl]).hitTargets.violations.map((v) => v.selector)));
""" % (json.dumps(ctrl_style), height, width, json.dumps(pseudo_style))
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        return json.loads(r.stdout)

    def test_hit_target_ignores_a_pseudo_box_with_pointer_events_none(self):
        self.assertEqual(self._hit_violations({}, {"pointerEvents": "none"}), ["button.x"])

    def test_hit_target_ignores_a_pseudo_box_that_is_not_rendered(self):
        self.assertEqual(self._hit_violations({}, {"display": "none"}), ["button.x"])
        self.assertEqual(self._hit_violations({}, {"visibility": "hidden"}), ["button.x"])

    def test_hit_target_clamps_a_pseudo_box_to_a_control_that_clips_it(self):
        for value in ("hidden", "clip"):
            self.assertEqual(self._hit_violations({"overflowX": value, "overflowY": value}, {}), ["button.x"])

    def test_hit_target_does_not_mix_axes_of_control_and_pseudo_box(self):
        self.assertEqual(self._hit_violations({}, {"height": "2px"}, width=16, height=24), ["button.x"])

    def test_clipping_keeps_a_scroller_that_overflows_a_clipping_ancestor(self):
        js = self.MOCK_DOM + """
const btn = el('button', 'cut', {}, { top: 20, left: 0, bottom: 38, right: 100 });
const scroller = el('div', 'scroll', { overflowX: 'auto', overflowY: 'auto' }, { top: 0, left: 0, bottom: 40, right: 200 }, { kids: [btn] });
const box = el('div', 'box', { overflow: 'hidden', overflowX: 'hidden', overflowY: 'hidden' }, { top: 0, left: 0, bottom: 26, right: 200 }, { kids: [scroller] });
console.log(JSON.stringify(run([box]).clipping.violations.map((v) => v.child)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout), ["button.cut"])

    def test_overflow_keeps_content_that_passes_the_separator_handle(self):
        js = self.MOCK_DOM + """
const handle = el('div', 'sdiv', { position: 'absolute' }, { top: 0, left: 298, bottom: 900, right: 306 }, { role: 'separator' });
const side = el('aside', 'sbar', {}, { top: 0, left: 49, bottom: 900, right: 298 }, { kids: [handle], clientWidth: 249, scrollWidth: 370 });
console.log(JSON.stringify(run([side], [side]).overflow.violations.map((v) => v.selector)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(json.loads(r.stdout), ["aside.sbar"])

    def test_clipping_skips_the_body_of_a_closed_details_but_not_its_summary_or_an_open_one(self):
        js = self.MOCK_DOM + """
const low = () => ({ top: 30, left: 0, bottom: 60, right: 100 });
const summary = el('summary', 'head', {}, low(), { kids: [el('button', 'in-summary', {}, low())] });
const shut = el('details', 'shut', {}, low(), { kids: [summary, el('div', 'body', {}, low(), { kids: [el('button', 'hidden', {}, low())] })] });
const open = el('details', 'open', {}, low(), { open: true, kids: [el('button', 'shown', {}, low())] });
const box = el('div', 'box', { overflow: 'hidden', overflowX: 'hidden', overflowY: 'hidden' }, { top: 0, left: 0, bottom: 20, right: 200 }, { kids: [shut, open] });
console.log(JSON.stringify(run([box]).clipping.violations.map((v) => v.child)));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(sorted(json.loads(r.stdout)), ["button.in-summary", "button.shown"])

    def _overlaps(self, body):
        js = self.MOCK_DOM + """
const at = (left, top, w = 100, h = 24) => ({ left, top, right: left + w, bottom: top + h });
""" + body + """
console.log(JSON.stringify(res.overlaps.violations.map((v) => [v.first, v.second].sort().join(' + ')).sort()));
"""
        r = run_node_eval(js)
        self.assertEqual(r.returncode, 0, r.stderr)
        return json.loads(r.stdout)

    def test_overlap_flags_a_pill_printed_over_a_control_and_two_stacked_pills(self):
        got = self._overlaps("""
const tools = el('div', 'tools', {}, at(0, 0, 400), { kids: [el('select', 'pick', {}, at(0, 0))] });
const strip = el('div', 'strip', {}, at(0, 40, 400), { kids: [
  el('span', 'u5-fleet-pill', { position: 'absolute' }, at(60, 4)), el('span', 'u5-fleet-pill two', { position: 'absolute' }, at(70, 6))] });
const res = run([tools, strip]);
""")
        self.assertEqual(got, [
            "select.pick + span.u5-fleet-pill",
            "select.pick + span.u5-fleet-pill.two",
            "span.u5-fleet-pill + span.u5-fleet-pill.two",
        ])

    def test_overlap_ignores_containment_overlays_menus_hidden_and_grazing_boxes(self):
        got = self._overlaps("""
const row = el('button', 'row', {}, at(0, 0, 200, 30));
const hit = el('button', 'count-hit', { position: 'absolute' }, at(40, 3, 28, 24));
const wrap = el('div', 'wrap', {}, at(0, 0, 200, 30), { kids: [row, hit] });
const card = el('button', 'card', {}, at(0, 100, 200, 80));
const add = el('button', 'add', { position: 'absolute' }, at(188, 128, 24, 24));
const node = el('div', 'node', {}, at(0, 100, 200, 80), { kids: [card, add] });
const menu = el('div', 'menu', {}, at(300, 0, 200, 200), { role: 'menu', kids: [el('button', 'item', {}, at(320, 10))] });
const under = el('button', 'under', {}, at(310, 20));
const gone = el('button', 'gone', { visibility: 'hidden' }, at(0, 300));
const ghost = el('button', 'ghost', { opacity: '0' }, at(10, 300));
const shown = el('button', 'shown', {}, at(20, 300));
const near = el('button', 'near', {}, at(119, 300));
const list = el('div', 'list', { overflowX: 'auto', overflowY: 'auto' }, at(0, 400, 200, 40), { kids: [el('button', 'scrolled-away', {}, at(0, 450))] });
const below = el('button', 'below', {}, at(0, 450));
const res = run([wrap, node, menu, under, gone, ghost, shown, near, list, below]);
""")
        self.assertEqual(got, [])


if __name__ == "__main__":
    unittest.main()
