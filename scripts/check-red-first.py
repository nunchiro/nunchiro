#!/usr/bin/env python3
"""Check that a fix pull request body satisfies the scorecard TR3 red-first proof rule.

Imports scripts/measure/scorecard.py read-only so the detection and proof regexes live in one place.
Usage:
  python3 -B scripts/check-red-first.py --title TITLE [--ref BRANCH] [BODY_FILE]
Reads BODY_FILE, or stdin when BODY_FILE is omitted or '-'.
Exit 0 when no red-first proof is required or the proof is valid; 1 when proof is missing or invalid; 2 on usage error.
"""
import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent / "measure"))
import scorecard  # noqa: E402


def needs_red_first(title: str, body: str, ref: str = "") -> bool:
    return bool(
        scorecard.FIX_TITLE.search(title)
        or scorecard.RED_FIRST.search(body)
        or ref.startswith("fix/")
    )


def explain_missing_proof(body: str) -> str:
    part = scorecard.RED_FIRST_PART.search(body)
    if not part:
        return (
            "missing a 'Red first' heading or line (for example '## Red first' or "
            "'Red first: ...'; a plain 'Red:' line does not satisfy the scorecard check)"
        )
    if not scorecard.TEST_NAME.search(part[0]):
        return (
            "the 'Red first' section does not name a test "
            "(for example tests/..., test_name, `test-name`, foo.spec.ts, or mod::test)"
        )
    return (
        "the 'Red first' section does not state a real failure "
        "(for example failed, panicked, or AssertionError — not '0 failed', 'not failing', or 'would fail')"
    )


def check(title: str, body: str, ref: str = "") -> tuple[bool, str]:
    if not needs_red_first(title, body, ref):
        return True, ""
    if scorecard.red_first(body):
        return True, ""
    reason = explain_missing_proof(body)
    msg = (
        f"check-messages: red-first proof required for fix PRs: {reason}. "
        "Add a 'Red first' section naming the test and the failure observed before the fix "
        "(scripts/red-first.sh prints one)."
    )
    return False, msg


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify scorecard red-first proof for fix pull requests."
    )
    parser.add_argument("--title", default="", help="Pull request title")
    parser.add_argument("--ref", default="", help="Optional head branch ref (e.g. fix/name)")
    parser.add_argument(
        "body_file",
        nargs="?",
        default="-",
        help="Path to file containing the pull request body, or '-' for stdin",
    )
    args = parser.parse_args(argv)

    if args.body_file == "-":
        body = sys.stdin.read()
    else:
        path = Path(args.body_file)
        if not path.is_file():
            print(f"check-red-first: no such file: {args.body_file}", file=sys.stderr)
            return 2
        body = path.read_text(encoding="utf-8", errors="replace")

    ok, msg = check(args.title, body, args.ref)
    if not ok:
        print(msg, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
