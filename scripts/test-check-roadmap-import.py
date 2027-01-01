#!/usr/bin/env python3
"""Unit tests for scripts/check-roadmap-import.py (read-only roadmap import verification)."""
from __future__ import annotations

import hashlib
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "check-roadmap-import.py"


def run_check(*args: str, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    merged = {k: v for k, v in os.environ.items() if k not in ("NUNCHIRO_HOME",)}
    if env:
        merged.update(env)
    return subprocess.run(
        [sys.executable, "-B", str(SCRIPT), *args],
        capture_output=True,
        text=True,
        env=merged,
        check=False,
    )


def tree_state(root: pathlib.Path) -> list[tuple[str, bytes]]:
    out: list[tuple[str, bytes]] = []
    for p in sorted(root.rglob("*")):
        rel = str(p.relative_to(root))
        if p.is_symlink():
            out.append((rel, b"LINK:" + os.fsencode(os.readlink(p))))
        elif p.is_file():
            out.append((rel, p.read_bytes()))
        else:
            out.append((rel, b"DIR"))
    return out


class TestCheckRoadmapImport(unittest.TestCase):
    def test_no_default_home_folder(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            fake_home = root / "user-home"
            nunchiro_home = fake_home / ".nunchiro"
            proj = root / "proj"
            (nunchiro_home / "roads").mkdir(parents=True)
            proj.mkdir()
            digest = hashlib.sha256(os.fsencode(os.path.realpath(proj))).hexdigest()
            (nunchiro_home / "roads" / f"{digest}.json").write_text(
                json.dumps({"v": 1, "stages": [{"name": "S", "cards": [{"id": "i1", "title": "Ship"}]}]}),
                encoding="utf-8",
            )
            rm = root / "roadmap.md"
            rm.write_text("1. Ship · open\n", encoding="utf-8")

            res = run_check(
                "--roadmap",
                str(rm),
                env={"HOME": str(fake_home), "NUNCHIRO_HOME": str(nunchiro_home)},
            )
            self.assertEqual(res.returncode, 2)
            self.assertIn("no default home", res.stderr)

            res2 = run_check("--roadmap", str(rm), "--home", str(nunchiro_home))
            self.assertEqual(res2.returncode, 2)

    def test_road_json_numbered_and_missing_and_read_only(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            rm = root / "roadmap.md"
            rm.write_text(
                "# Roadmap\n\n1. Search box and index · done\n2. Keyboard shortcuts · open\n",
                encoding="utf-8",
            )
            show = root / "show.json"
            show.write_text(
                json.dumps(
                    {
                        "stages": [
                            {
                                "name": "Now",
                                "cards": [
                                    {"card": {"id": "t1@10", "title": "Search box and index"}, "state": "done"},
                                    {"card": {"id": "i2", "title": "Keyboard shortcut help"}, "state": "idea"},
                                ],
                            }
                        ]
                    }
                ),
                encoding="utf-8",
            )
            before = tree_state(root)
            res = run_check("--roadmap", str(rm), "--road-json", str(show))
            self.assertEqual(res.returncode, 1)
            self.assertIn("matched 1/2; missing 1", res.stdout)
            self.assertIn(f"{rm}:4: Keyboard shortcuts", res.stdout)
            self.assertIn("near: i2", res.stdout)
            self.assertEqual(tree_state(root), before)

            # With exact match added, exits 0.
            show_all = root / "show-all.json"
            show_all.write_text(
                json.dumps(
                    {
                        "stages": [
                            {
                                "name": "Now",
                                "cards": [
                                    {"card": {"id": "t1@10", "title": "Search box and index"}, "state": "done"},
                                    {"card": {"id": "i3", "title": "Keyboard shortcuts"}, "state": "idea"},
                                ],
                            }
                        ]
                    }
                ),
                encoding="utf-8",
            )
            res_ok = run_check("--roadmap", str(rm), "--road-json", str(show_all))
            self.assertEqual(res_ok.returncode, 0, res_ok.stdout + res_ok.stderr)
            self.assertIn("matched 2/2; missing 0", res_ok.stdout)

    def test_entry_regex_on_html_and_markdown_headings(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            page = root / "plan.html"
            page.write_text(
                "<html><body>\n"
                "  <h2>Old Plan</h2>\n"
                "  <ul>\n"
                "    <li><strong>Fast &amp; safe sync</strong></li>\n"
                "    <li>Offline mode</li>\n"
                "  </ul>\n"
                "</body></html>\n",
                encoding="utf-8",
            )
            show = root / "road.json"
            show.write_text(
                json.dumps(
                    {
                        "v": 1,
                        "stages": [
                            {"name": "M1", "cards": [{"id": "i1", "title": "Fast & safe sync"}]}
                        ],
                    }
                ),
                encoding="utf-8",
            )
            res = run_check(
                "--roadmap",
                str(page),
                "--road-json",
                str(show),
                "--entry",
                r"<li>(.*?)</li>",
            )
            self.assertEqual(res.returncode, 1)
            self.assertIn("matched 1/2; missing 1", res.stdout)
            self.assertIn(f"{page}:5: Offline mode", res.stdout)

            # Markdown headings with --entry REGEX.
            md = root / "plan.md"
            md.write_text("### M1: First release (Done)\n### M2: Hardening\n", encoding="utf-8")
            show_md = root / "road-md.json"
            show_md.write_text(
                json.dumps(
                    {
                        "v": 1,
                        "stages": [
                            {
                                "name": "Stages",
                                "cards": [
                                    {"id": "i1", "title": "First release"},
                                    {"id": "i2", "title": "Hardening"},
                                ],
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )
            res_md = run_check(
                "--roadmap",
                str(md),
                "--road-json",
                str(show_md),
                "--entry",
                r"^###\s+M\d+:\s*(.+?)(?:\s*\([^)]*\))?$",
            )
            self.assertEqual(res_md.returncode, 0, res_md.stdout + res_md.stderr)

            # Non-matching regex fails loudly (exit 2), never false green.
            res_empty = run_check(
                "--roadmap",
                str(md),
                "--road-json",
                str(show_md),
                "--entry",
                r"^NEVER_MATCHES (.+)$",
            )
            self.assertEqual(res_empty.returncode, 2)

    def test_explicit_home_worktree_live_ledger_title_and_map(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            home = root / "nunchiro-home"
            proj = root / "repo"
            wt = root / "wt-1"
            (home / "roads").mkdir(parents=True)
            proj.mkdir()
            wt.mkdir()
            cproj = os.path.realpath(proj)
            cwt = os.path.realpath(wt)
            (home / "worktrees.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "worktrees": [{"path": cwt, "project": cproj, "branch": "b", "label": "l"}],
                    }
                ),
                encoding="utf-8",
            )
            digest = hashlib.sha256(os.fsencode(cproj)).hexdigest()
            (home / "roads" / f"{digest}.json").write_text(
                json.dumps(
                    {
                        "v": 1,
                        "stages": [
                            {
                                "name": "Now",
                                "cards": [
                                    {"id": "t5@100", "title": "Old card title"},
                                    {"id": "i9", "title": "Renamed destination"},
                                ],
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )
            (home / "ledger.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "tasks": [
                            {"id": "t5", "created": 100, "place": cproj, "title": "Live ledger title"}
                        ],
                    }
                ),
                encoding="utf-8",
            )
            rm = root / "old.md"
            rm.write_text("- [x] Live ledger title\n- [ ] Former name\n", encoding="utf-8")
            mp = root / "map.txt"
            mp.write_text("Former name => i9\n", encoding="utf-8")

            before = tree_state(root)
            res = run_check(
                "--roadmap",
                str(rm),
                "--home",
                str(home),
                "--project",
                str(wt),
                "--map",
                str(mp),
            )
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(tree_state(root), before)

            # Map pointing to nonexistent card does not count as matched.
            bad_map = root / "bad-map.txt"
            bad_map.write_text("Former name => i999\n", encoding="utf-8")
            res_bad = run_check(
                "--roadmap",
                str(rm),
                "--home",
                str(home),
                "--project",
                str(wt),
                "--map",
                str(bad_map),
            )
            self.assertEqual(res_bad.returncode, 1)
            self.assertIn("i999 not found", res_bad.stdout)

            notes = proj / ".nunchiro" / "notes"
            notes.mkdir(parents=True)
            source = notes / "roadmap.md"
            archive = notes / "roadmap-archive" / source.name
            args = ["--archive", "--home", str(home), "--project", str(proj), "--roadmap", str(source)]
            for extra, code in [
                ("2. Unknown · waiting", 1),
                ("2. Old card title", 2),
                ("unparsed milestone", 2),
                ("2. Renamed destination · waiting", 0),
                ("2. Renamed destination · waiting", 2),
            ]:
                with self.subTest(extra=extra, code=code):
                    content = f"# Roadmap\n\n1. Live ledger title · done\n{extra}\n".encode()
                    source.write_bytes(content)
                    result = run_check(*args)
                    self.assertEqual(result.returncode, code, result.stderr)
                    self.assertEqual(source.exists(), code != 0)
                    self.assertEqual((source if code else archive).read_bytes(), content)

            # Symlinked road file is refused (fail-closed).
            road_file = home / "roads" / f"{digest}.json"
            road_file.unlink()
            road_file.symlink_to(root / "outside.json")
            res_sym = run_check("--roadmap", str(rm), "--home", str(home), "--project", str(proj))
            self.assertEqual(res_sym.returncode, 2)


if __name__ == "__main__":
    unittest.main()
