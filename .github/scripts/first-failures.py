"""The first failures of tests that ran again (the retries of scripts/nextest.toml), by name and message, in the log and
in the run summary: a test that passed the second time would leave no trace there. Reads nextest's JUnit reports under
target/nextest. Never fails the job: the test step before it has the verdict."""
import glob
import os
import xml.etree.ElementTree as ET


def first_failures(path):
    for case in ET.parse(path).getroot().iter("testcase"):
        for kind, then in (("flakyFailure", "passed"), ("rerunFailure", "failed again")):
            first = case.find(kind)
            if first is not None:
                # After two failures the report keeps the first one as `failure`, the second one as `rerunFailure`.
                first = first if kind == "flakyFailure" else case.find("failure")
                text = (first.text or first.get("message") or "no message").strip().replace("```", "'''")
                yield f"- **{case.get('name')}** failed, then {then}\n\n```text\n{text[-2000:]}\n```\n"


if __name__ == "__main__":
    try:
        found = [f for path in glob.glob("target/nextest/*/junit.xml") for f in first_failures(path)]
    except (OSError, ET.ParseError) as e:
        found = [f"- the test report could not be read: {e}\n"]
    if found:
        out = "### First failures of tests that ran again\n\n" + "\n".join(found)
        print(out)
        with open(os.environ.get("GITHUB_STEP_SUMMARY") or os.devnull, "a") as f:
            f.write(out)
