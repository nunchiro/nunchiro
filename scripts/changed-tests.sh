#!/bin/sh
# Before a pull request: choose and run the tests a change can break, not the whole set (CONTRIBUTING.md, "Tests a
# change can break"). The rules and their blind spots are in scripts/changed-tests.py's header.
#   sh scripts/changed-tests.sh [<base ref>] [--print] [--web] [--app] [--files-from F --diff-from D]
# Base default origin/main. --print chooses and prints without running. Exit: the chosen tests' result (0 when none).
# It only reads the repository and runs tests; CI does not call it (the merge queue still runs everything).
exec python3 -B "$(dirname "$0")/changed-tests.py" "$@"
