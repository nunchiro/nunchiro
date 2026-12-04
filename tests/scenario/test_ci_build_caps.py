"""CI build-cap and stamped-core feature-unification invariants in .github/workflows/ci.yml."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CI_YML = ROOT / ".github/workflows/ci.yml"


def step_block(text: str, run_fragment: str) -> str:
    """Return the YAML step block containing `run_fragment` up to the next step or job."""
    m = re.search(rf"(?m)^(?P<indent>[ ]+)-[^\n]*{re.escape(run_fragment)}[^\n]*\n", text)
    if not m:
        return ""
    indent = m.group("indent")
    rest = text[m.end():]
    end = re.search(rf"(?m)^(?:{indent}-|[ ]{{0,{len(indent) - 1}}}\S)", rest)
    return text[m.start(): m.end() + (end.start() if end else len(rest))]


class CiBuildCaps(unittest.TestCase):
    def test_stamped_core_build_preserves_workspace_feature_unification(self):
        text = CI_YML.read_text(encoding="utf-8")
        self.assertIn(
            "NUNCHIRO_BUILD=2 cargo build --locked --workspace --bin nunchiro --test version",
            text,
            "stamped core build must use --workspace --bin nunchiro --test version to avoid recompiling nunchiro-core",
        )
        block = step_block(text, "NUNCHIRO_BUILD=2 cargo build")
        self.assertIn("CARGO_BUILD_JOBS:", block)
        self.assertIn("NUNCHIRO_RUSTC_SLOTS:", block)

    def test_cargo_overrides_do_not_leak_into_scenario_tests(self):
        text = CI_YML.read_text(encoding="utf-8")
        for frag in ("cargo clippy --workspace", "cargo nextest archive --workspace", ".github/scripts/web-core.sh"):
            block = step_block(text, frag)
            self.assertIn("CARGO_BUILD_JOBS:", block, frag)
            self.assertIn("NUNCHIRO_RUSTC_SLOTS:", block, frag)
        scenario = step_block(text, "scripts/scenario-tests.sh")
        self.assertIn("SCENARIO_JOBS:", scenario)
        self.assertNotIn("NUNCHIRO_RUSTC_SLOTS:", scenario)


if __name__ == "__main__":
    unittest.main()
