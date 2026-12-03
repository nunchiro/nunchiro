#!/bin/sh
# Appends one line to the private review record (MEASURE_LANE_RECORD; without it, lane-record.jsonl beside the main CI
# log, in .scratch/fable of the main checkout, also from a worktree) with the local time. The line goes through
# scripts/measure-dev-speed.py --record, which refuses a bad one whole, so writer and reader share one schema.
# Usage: scripts/lane-log.sh coverage_start [--at ISO] [--note TEXT]
#        scripts/lane-log.sh review (--pr N | --branch NAME) --verdict accept|reject [--sha SHA] [--by WHO] [--note TEXT]
#        scripts/lane-log.sh task|review_start|verdict|look|ask|answer (--pr N | --branch NAME) [...]
# "review" is a verdict. Exit 2 on a bad line.
set -eu
[ $# -ge 1 ] || { echo "usage: $0 coverage_start|review|task|review_start|verdict|look|ask|answer [options]" >&2; exit 2; }
kind=$1
shift
[ "$kind" != review ] || kind=verdict
# date writes the zone as +hhmm; ISO 8601 readers want +hh:mm. A given --at comes later and wins.
now=$(date +%Y-%m-%dT%H:%M:%S%z | sed 's/..$/:&/')
exec python3 -B "$(dirname "$0")/measure-dev-speed.py" --record "$kind" --at "$now" "$@"
