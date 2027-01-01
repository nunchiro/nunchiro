#!/usr/bin/env python3
"""Check that every entry in an old roadmap file has a card on a project's Board road.

Reads a Board ONLY from a saved `nunchiro task road show` JSON (`--road-json`) or an explicit
`--home DIR --project DIR`. Never defaults to the user's home folder or $NUNCHIRO_HOME, and writes
only with --archive after verifying every entry of a standard project notes file.

Exit codes: 0 all entries matched, 1 one or more entries missing, 2 usage/input/empty error.
"""
from __future__ import annotations

import argparse
import hashlib
import difflib
import html
import json
import os
import pathlib
import re
import sys
from dataclasses import dataclass

DEFAULT_PATTERNS = (
    r"^[ \t]*\d+\.[ \t]+(.+?)(?:[ \t]+·[ \t]+.*)?$",
    r"^[ \t]*[-*][ \t]+\[[ xX]\][ \t]+(.+)$",
)
TAG_RE = re.compile(r"<[^>]+>")
WS_RE = re.compile(r"\s+")


@dataclass(frozen=True)
class Entry:
    line: int
    raw: str
    title: str
    norm: str


@dataclass(frozen=True)
class Card:
    id: str
    short_id: str | None
    stage: str
    titles: tuple[str, ...]
    norms: tuple[str, ...]


def normalize(text: str) -> str:
    s = WS_RE.sub(" ", text).strip()
    s = s.strip("`*_\"'")
    s = s.rstrip(".:;")
    return WS_RE.sub(" ", s).strip().casefold()


def clean_extracted(text: str, strip_html: bool) -> str:
    if strip_html:
        text = html.unescape(TAG_RE.sub(" ", text))
    return WS_RE.sub(" ", text).strip()


def reject_symlink(path: pathlib.Path, label: str) -> None:
    if path.is_symlink():
        raise ValueError(f"{label} must not be a symlink: {path}")


def read_json_file(path: pathlib.Path, label: str) -> object:
    reject_symlink(path, label)
    if not path.is_file():
        raise ValueError(f"{label} not found: {path}")
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ValueError(f"cannot read {label} ({path}): {exc}") from exc


def resolve_road_project(home: pathlib.Path, project: pathlib.Path) -> pathlib.Path:
    canon = pathlib.Path(os.path.realpath(project))
    wt_file = home / "worktrees.json"
    if not wt_file.exists() and not wt_file.is_symlink():
        return canon
    data = read_json_file(wt_file, "worktrees.json")
    if not isinstance(data, dict) or data.get("version") != 1:
        raise ValueError(f"invalid worktrees.json in {home}")
    rows = data.get("worktrees")
    if not isinstance(rows, list) or len(rows) > 4096:
        raise ValueError(f"invalid worktrees.json in {home}")
    owners = [
        w.get("project")
        for w in rows
        if isinstance(w, dict) and w.get("path") == str(canon)
    ]
    if not owners:
        return canon
    if len(owners) > 1 or not isinstance(owners[0], str) or not os.path.isabs(owners[0]) or owners[0] == str(canon):
        raise ValueError(f"ambiguous project for worktree: {canon}")
    return pathlib.Path(owners[0])


def load_live_titles(home: pathlib.Path, root: pathlib.Path) -> dict[str, str]:
    ledger_file = home / "ledger.json"
    if not ledger_file.exists() and not ledger_file.is_symlink():
        return {}
    data = read_json_file(ledger_file, "ledger.json")
    if not isinstance(data, dict) or not isinstance(data.get("tasks"), list):
        return {}
    out: dict[str, str] = {}
    root_str = str(root)
    for task in data["tasks"]:
        if not isinstance(task, dict) or task.get("place") != root_str:
            continue
        tid = task.get("id")
        created = task.get("created")
        title = task.get("title")
        if isinstance(tid, str) and isinstance(created, int) and isinstance(title, str):
            out[f"{tid}@{created}"] = title
    return out


def load_board_cards(
    road_json: str | None,
    home: pathlib.Path | None,
    project: pathlib.Path | None,
) -> list[Card]:
    live_titles: dict[str, str] = {}
    if road_json is not None:
        if road_json == "-":
            try:
                data = json.loads(sys.stdin.read())
            except json.JSONDecodeError as exc:
                raise ValueError(f"invalid JSON on stdin: {exc}") from exc
        else:
            data = read_json_file(pathlib.Path(road_json), "road JSON")
    else:
        assert home is not None and project is not None
        reject_symlink(home, "home")
        roads_dir = home / "roads"
        reject_symlink(roads_dir, "roads directory")
        root = resolve_road_project(home, project)
        digest = hashlib.sha256(os.fsencode(str(root))).hexdigest()
        road_path = roads_dir / f"{digest}.json"
        data = read_json_file(road_path, "project road")
        if not isinstance(data, dict) or data.get("v") != 1:
            raise ValueError("invalid project road version")
        live_titles = load_live_titles(home, root)

    if not isinstance(data, dict) or not isinstance(data.get("stages"), list):
        raise ValueError("road JSON must be an object with a 'stages' list")

    cards: list[Card] = []
    for stage in data["stages"]:
        if not isinstance(stage, dict):
            continue
        stage_name = str(stage.get("name", ""))
        raw_cards = stage.get("cards")
        if not isinstance(raw_cards, list):
            continue
        for item in raw_cards:
            if not isinstance(item, dict):
                continue
            c = item["card"] if isinstance(item.get("card"), dict) else item
            cid = c.get("id")
            title = c.get("title")
            if not isinstance(cid, str) or not isinstance(title, str):
                continue
            titles = [title]
            live = live_titles.get(cid)
            if live and live != title:
                titles.append(live)
            short_id = cid.split("@", 1)[0] if "@" in cid else None
            norms = tuple(dict.fromkeys(normalize(t) for t in titles if normalize(t)))
            cards.append(Card(cid, short_id, stage_name, tuple(titles), norms))
    return cards


def extract_entries(
    roadmap_path: pathlib.Path,
    patterns: list[str],
    strip_html: bool,
) -> tuple[bytes, list[Entry]]:
    reject_symlink(roadmap_path, "roadmap file")
    if not roadmap_path.is_file():
        raise ValueError(f"roadmap file not found: {roadmap_path}")
    try:
        checked = roadmap_path.read_bytes()
        text = checked.decode("utf-8").replace("\r\n", "\n")
    except (OSError, UnicodeDecodeError) as exc:
        raise ValueError(f"cannot read roadmap file ({roadmap_path}): {exc}") from exc

    compiled: list[re.Pattern[str]] = []
    for pat in patterns:
        try:
            compiled.append(re.compile(pat, re.MULTILINE))
        except re.error as exc:
            raise ValueError(f"invalid --entry regex {pat!r}: {exc}") from exc

    found: list[tuple[int, int, Entry]] = []
    seen: set[tuple[int, str]] = set()
    for rx in compiled:
        for m in rx.finditer(text):
            if "title" in rx.groupindex:
                raw = m.group("title") or ""
            elif m.lastindex:
                raw = m.group(1) or ""
            else:
                raw = m.group(0)
            title = clean_extracted(raw, strip_html)
            norm = normalize(title)
            if not norm:
                continue
            line_no = text.count("\n", 0, m.start()) + 1
            key = (line_no, norm)
            if key in seen:
                continue
            seen.add(key)
            found.append((line_no, m.start(), Entry(line_no, raw.strip(), title, norm)))
    found.sort(key=lambda t: (t[0], t[1]))
    return checked, [item[2] for item in found]


def load_mapping(map_path: pathlib.Path | None) -> dict[str, str]:
    if map_path is None:
        return {}
    reject_symlink(map_path, "mapping file")
    if not map_path.is_file():
        raise ValueError(f"mapping file not found: {map_path}")
    try:
        lines = map_path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError) as exc:
        raise ValueError(f"cannot read mapping file ({map_path}): {exc}") from exc
    out: dict[str, str] = {}
    for idx, line in enumerate(lines, 1):
        s = line.strip()
        if not s or s.startswith("#"):
            continue
        if "=>" in s:
            left, right = s.split("=>", 1)
        elif "\t" in s:
            left, right = s.split("\t", 1)
        else:
            raise ValueError(f"mapping line {idx} must use 'old title => card_id' or tab")
        norm = normalize(left)
        cid = right.strip()
        if not norm or not cid:
            raise ValueError(f"mapping line {idx} has empty title or card id")
        out[norm] = cid
    return out


def nearest_card(entry_norm: str, cards: list[Card]) -> Card | None:
    # Similar spellings help the owner review a miss. They never count as a match.
    by_title = {title: card for card in cards for title in card.norms}
    close = difflib.get_close_matches(entry_norm, by_title, n=1, cutoff=0.75)
    return by_title[close[0]] if close else None


def check_entries(
    entries: list[Entry],
    cards: list[Card],
    mapping: dict[str, str],
) -> tuple[list[dict[str, object]], list[dict[str, object]]]:
    by_norm: dict[str, Card] = {}
    by_id: dict[str, Card] = {}
    for card in cards:
        by_id[card.id] = card
        if card.short_id:
            by_id.setdefault(card.short_id, card)
        for n in card.norms:
            by_norm.setdefault(n, card)

    matched: list[dict[str, object]] = []
    missing: list[dict[str, object]] = []
    for entry in entries:
        mapped_id = mapping.get(entry.norm)
        if mapped_id is not None:
            card = by_id.get(mapped_id)
            if card is not None:
                matched.append(
                    {
                        "line": entry.line,
                        "title": entry.title,
                        "card": card.id,
                        "stage": card.stage,
                        "via": "map",
                    }
                )
            else:
                missing.append(
                    {
                        "line": entry.line,
                        "title": entry.title,
                        "note": f"mapped card {mapped_id} not found on Board",
                    }
                )
            continue

        card = by_norm.get(entry.norm)
        if card is not None:
            matched.append(
                {
                    "line": entry.line,
                    "title": entry.title,
                    "card": card.id,
                    "stage": card.stage,
                    "via": "title",
                }
            )
            continue

        near = nearest_card(entry.norm, cards)
        row: dict[str, object] = {"line": entry.line, "title": entry.title}
        if near is not None:
            row["near"] = {"card": near.id, "title": near.titles[0], "stage": near.stage}
        missing.append(row)
    return matched, missing


def archive_notes(args: argparse.Namespace, source: pathlib.Path, checked: bytes, matches: list[dict[str, object]]) -> pathlib.Path:
    """Move only the standard project notes file, after every row has a distinct destination."""
    if not args.home or not args.project or args.entries or args.strip_html or args.allow_empty:
        raise ValueError("archive requires --home and --project with the default entry format")
    root = resolve_road_project(pathlib.Path(args.home), pathlib.Path(args.project))
    notes = root / ".nunchiro" / "notes"
    reject_symlink(notes.parent, "project notes parent")
    reject_symlink(notes, "project notes directory")
    reject_symlink(source, "roadmap file")
    if source.resolve(strict=True) != notes / "roadmap.md":
        raise ValueError("only this project's .nunchiro/notes/roadmap.md can be archived")
    if not matches or len({item["card"] for item in matches}) != len(matches):
        raise ValueError("archive needs a different Board card for each entry")
    covered = {item["line"] for item in matches}
    intro = "Milestones and their test command, one a line: `1. Title · status`."
    for line, raw in enumerate(checked.decode("utf-8").splitlines(), 1):
        if line not in covered and raw.strip() not in ("", "# Roadmap", intro):
            raise ValueError(f"{source}:{line}: unrecognized entry, file kept: {raw}")
    if source.read_bytes() != checked:
        raise ValueError("roadmap changed during the check, file kept")
    folder = notes / "roadmap-archive"
    # Reserve a new directory so no earlier archive can be overwritten.
    folder.mkdir(mode=0o700)
    return source.rename(folder / "roadmap.md")


def parse_args(argv: list[str]) -> argparse.Namespace:
    p = argparse.ArgumentParser(
        description=(
            "Check that every entry in an old roadmap file has a card on the Board. "
            "Requires --road-json or (--home and --project); never defaults to the user's home."
        )
    )
    p.add_argument("--roadmap", required=True, help="Path to the old roadmap file (Markdown or HTML).")
    p.add_argument("--road-json", help="Saved `nunchiro task road show` JSON file (or '-' for stdin).")
    p.add_argument("--home", help="Explicit Nunchiro data folder (must be paired with --project).")
    p.add_argument("--project", help="Project or worktree path (must be paired with --home).")
    p.add_argument(
        "--entry",
        action="append",
        dest="entries",
        metavar="REGEX",
        help="Regex selecting roadmap entries (uses named group 'title', group 1, or full match). Repeatable.",
    )
    p.add_argument(
        "--strip-html",
        action="store_true",
        help="Strip HTML tags and unescape entities in extracted entries (automatic for .html/.htm files).",
    )
    p.add_argument("--map", dest="map_file", help="Optional file mapping renamed titles: `old title => card_id`.")
    p.add_argument("--allow-empty", action="store_true", help="Exit 0 when the roadmap file yields 0 entries.")
    p.add_argument("--archive", action="store_true", help="Move a fully matched project notes roadmap to a new roadmap-archive folder.")
    p.add_argument("--json", action="store_true", help="Print JSON output.")
    return p.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    has_json = args.road_json is not None
    has_home = args.home is not None or args.project is not None
    if has_json == has_home:
        print(
            "error: pass either --road-json FILE or both --home DIR and --project DIR (no default home)",
            file=sys.stderr,
        )
        return 2
    if has_home and (args.home is None or args.project is None):
        print("error: --home and --project must be given together", file=sys.stderr)
        return 2

    roadmap_path = pathlib.Path(args.roadmap)
    strip_html = args.strip_html or roadmap_path.suffix.lower() in (".html", ".htm")
    patterns = args.entries if args.entries else list(DEFAULT_PATTERNS)

    try:
        cards = load_board_cards(
            args.road_json,
            pathlib.Path(args.home) if args.home else None,
            pathlib.Path(args.project) if args.project else None,
        )
        checked, entries = extract_entries(roadmap_path, patterns, strip_html)
        mapping = load_mapping(pathlib.Path(args.map_file) if args.map_file else None)
    except (ValueError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    if not entries and not args.allow_empty:
        print(
            f"error: no roadmap entries matched in {roadmap_path} (check --entry REGEX or pass --allow-empty)",
            file=sys.stderr,
        )
        return 2

    matched, missing = check_entries(entries, cards, mapping)
    if args.archive and not missing:
        try:
            archived = archive_notes(args, roadmap_path, checked, matched)
            print(f"archived to {archived}", file=sys.stderr)
        except (ValueError, OSError) as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 2
    if args.json:
        print(
            json.dumps(
                {
                    "roadmap": str(roadmap_path),
                    "total": len(entries),
                    "matched": matched,
                    "missing": missing,
                },
                indent=2,
            )
        )
    else:
        print(f"matched {len(matched)}/{len(entries)}; missing {len(missing)}")
        for item in missing:
            extra = ""
            if "note" in item:
                extra = f" ({item['note']})"
            elif "near" in item:
                near = item["near"]
                assert isinstance(near, dict)
                extra = f" (near: {near['card']} {near['title']!r})"
            print(f"{roadmap_path}:{item['line']}: {item['title']}{extra}")
    return 0 if not missing else 1


if __name__ == "__main__":
    raise SystemExit(main())
