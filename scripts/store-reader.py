#!/usr/bin/env python3
"""Independent Nunchiro SQLite store reader & verifier from TABLES.md alone (stdlib only)."""
import argparse, collections, hashlib, json, pathlib, shutil, sqlite3, struct, sys, tempfile

APP_ID, SCHEMA_VER, PAGE_SIZE = 0x4E554E43, 1, 4096
TABLES = ("meta", "project", "record", "line", "save", "change", "words", "to_send")
BOARD_MAPS = ("seen", "held", "resolved", "done_at", "item_meta")
MAP_KINDS = {"place", "hosted", "take", "ledger", *BOARD_MAPS, "board", "road", "road_previous", "package"}
KINDS = {"task", "card", "deleted", *MAP_KINDS}
LIMITS = {"kind": 64, "pid": 64, "store": 64, "key": 1024, "why": 1024, "who": 256, "app": 256, "body": 4_194_304}

def jload(text):
    def bad(tok): raise ValueError(f"non-JSON constant: {tok}")
    return json.loads(text, parse_constant=bad)

def json_eq(a, b):
    if type(a) is not type(b): return False
    if isinstance(a, dict): return a.keys() == b.keys() and all(json_eq(a[k], b[k]) for k in a)
    if isinstance(a, list): return len(a) == len(b) and all(json_eq(x, y) for x, y in zip(a, b))
    return a == b

def check_str(errs, label, val, limit, nullable=False):
    if val is None:
        if not nullable: errs.append(f"{label} is NULL")
        return
    raw = val.encode("utf-8") if isinstance(val, str) else b""
    if not isinstance(val, str) or not raw or b"\x00" in raw or len(raw) > limit: errs.append(f"{label} invalid ({len(raw)}B)")

def open_copy(db_path, tmpdir):
    src, dst = pathlib.Path(db_path), pathlib.Path(tmpdir) / "nunchiro.db"
    shutil.copy2(src, dst)
    wal = pathlib.Path(f"{src}-wal")
    if wal.exists(): shutil.copy2(wal, pathlib.Path(f"{dst}-wal"))
    hdr = dst.read_bytes()[:100]
    if len(hdr) < 100 or hdr[:16] != b"SQLite format 3\x00" or hdr[16:18] != b"\x10\x00": raise ValueError("not 4096B-page SQLite 3")
    con = sqlite3.connect(dst); con.row_factory = sqlite3.Row; con.execute("PRAGMA synchronous=OFF")
    for p, want in (("application_id", APP_ID), ("user_version", SCHEMA_VER), ("page_size", PAGE_SIZE), ("encoding", "UTF-8"), ("journal_mode", "wal")):
        got = con.execute(f"PRAGMA {p}").fetchone()[0]
        if (got.lower() if p == "journal_mode" else got) != want: raise ValueError(f"PRAGMA {p}={got!r} != {want!r}")
    if not wal.exists() and (struct.unpack(">I", hdr[68:72])[0] != APP_ID or struct.unpack(">I", hdr[60:64])[0] != SCHEMA_VER):
        raise ValueError("main header application_id/user_version mismatch")
    return con

def check_invariants(con, after_import, notes):
    errs = []
    if [r[0] for r in con.execute("PRAGMA quick_check")] != ["ok"]: errs.append("PRAGMA quick_check failed")
    if con.execute("PRAGMA foreign_key_check").fetchall(): errs.append("PRAGMA foreign_key_check failed")
    ddls = {r[0]: (r[1] or "").upper() for r in con.execute("SELECT name, sql FROM sqlite_master WHERE type='table'")}
    for t in TABLES:
        if t not in ddls or "STRICT" not in ddls[t]: errs.append(f"table {t} missing or not STRICT")
    meta = {r[0]: r[1] for r in con.execute("SELECT key, value FROM meta")}
    if not {"store", "head", "save", "complete_from"}.issubset(meta): return errs + ["meta missing key"], {}
    check_str(errs, "meta.store", meta["store"], LIMITS["store"])
    head, save_n, comp = int(meta["head"]), int(meta["save"]), int(meta["complete_from"])
    if after_import and (head, save_n, comp) != (0, 0, 1): errs.append(f"after-import meta: {(head, save_n, comp)}")
    projs, saves = {}, set()
    for r in con.execute("SELECT id, kind, path, last_path FROM project"):
        check_str(errs, f"project.id({r['id']})", r["id"], LIMITS["pid"])
        if r["kind"] not in ("home", "folder") or r["last_path"] is None: errs.append(f"bad project {r['id']}")
        if r["path"] is None: notes.append(f"project {r['id']} path=NULL (using last_path={r['last_path']})")
        if after_import and r["path"] != r["last_path"]: errs.append(f"project {r['id']} path != last_path")
        projs[r["id"]] = r["path"] if r["path"] is not None else r["last_path"]
    for r in con.execute("SELECT id, who, started, why, app FROM save"):
        saves.add(r["id"])
        if r["id"] > save_n or r["started"] not in ("button", "command", "schedule", "rule", "unknown"): errs.append(f"bad save {r['id']}")
        check_str(errs, f"save.who({r['id']})", r["who"], LIMITS["who"]); check_str(errs, f"save.why({r['id']})", r["why"], LIMITS["why"], True); check_str(errs, f"save.app({r['id']})", r["app"], LIMITS["app"])
    ch_rows = con.execute("SELECT n, save, kind, key, stays FROM change").fetchall()
    w_rows = con.execute("SELECT n, save, whose, heard FROM words").fetchall()
    if after_import and (saves or ch_rows or w_rows): errs.append("save/change/words non-empty after import")
    ch_ns, w_ns = {r["n"] for r in ch_rows}, {r["n"] for r in w_rows}
    if ch_ns & w_ns: errs.append(f"n in both change and words: {sorted(ch_ns & w_ns)[:5]}")
    all_ns = ch_ns | w_ns
    if any(n > head for n in all_ns): errs.append("change/words n > meta.head")
    if comp <= head and (set(range(comp, head + 1)) - all_ns): errs.append(f"missing sequence numbers in [{comp}..{head}]")
    max_ch, by_save = {}, collections.defaultdict(list)
    for r in ch_rows:
        if r["save"] not in saves or r["stays"] not in (None, 0, 1): errs.append(f"bad change.n={r['n']}")
        max_ch[(r["kind"], r["key"])] = max(max_ch.get((r["kind"], r["key"]), -1), r["n"])
        if r["n"] >= comp: by_save[r["save"]].append(r["n"])
    for r in w_rows:
        if r["whose"] not in ("owner", "review") or r["heard"] not in (0, 1): errs.append(f"bad words.n={r['n']}")
        if r["n"] >= comp: by_save[r["save"]].append(r["n"])
    for sid, ns in by_save.items():
        ns.sort()
        if ns != list(range(ns[0], ns[-1] + 1)): errs.append(f"non-contiguous numbers for save {sid}")
    for r in con.execute("SELECT kind, key, place, body, n FROM record"):
        check_str(errs, f"kind({r['kind']})", r["kind"], LIMITS["kind"]); check_str(errs, f"key({r['key']})", r["key"], LIMITS["key"]); check_str(errs, f"body({r['kind']}/{r['key']})", r["body"], LIMITS["body"])
        if r["kind"] not in KINDS: errs.append(f"unknown record.kind: {r['kind']}")
        if r["n"] > head or (after_import and r["n"] != 0): errs.append(f"bad record.n {r['kind']}/{r['key']}={r['n']}")
        if after_import and r["kind"] in MAP_KINDS and r["place"] != 0: errs.append(f"map {r['kind']} place={r['place']}")
        try: jload(r["body"])
        except Exception as e: errs.append(f"invalid JSON {r['kind']}/{r['key']}: {e}")
        hi = max_ch.get((r["kind"], r["key"]))
        if hi is not None and hi >= comp:
            if r["n"] != hi: errs.append(f"record.n mismatch {r['kind']}/{r['key']}: {r['n']} != {hi}")
        elif r["n"] >= comp: errs.append(f"record {r['kind']}/{r['key']} n={r['n']} >= complete_from without change")
    for r in con.execute("SELECT id, kind, state FROM to_send"):
        if r["kind"] not in ("quota", "after", "take", "legacy") or r["state"] not in ("waiting", "held"): errs.append(f"bad to_send {r['id']}")
    return errs, projs

def expand_task(obj, projs, errs):
    if not isinstance(obj, dict): return obj
    def ep(v, ctx):
        if not isinstance(v, str) or not v.startswith("project:"): return v
        pid, *rest = v[8:].split("/", 1)
        if pid not in projs: errs.append(f"unknown project id in {ctx}: {v}"); return v
        return f"{projs[pid]}/{rest[0]}" if rest else projs[pid]
    out = dict(obj)
    if "place" in out: out["place"] = ep(out["place"], "task.place")
    if isinstance(out.get("worktrees"), list): out["worktrees"] = [ep(w, "task.worktrees") for w in out["worktrees"]]
    if isinstance(out.get("ready"), dict) and "worktree" in out["ready"]: out["ready"] = dict(out["ready"], worktree=ep(out["ready"]["worktree"], "task.ready.worktree"))
    if isinstance(out.get("seats"), list): out["seats"] = [dict(s, worktree=ep(s["worktree"], "task.seats.worktree")) if isinstance(s, dict) and "worktree" in s else s for s in out["seats"]]
    return out

def ordered(con, kind):
    return con.execute("SELECT key, place, project, body FROM record WHERE kind=? ORDER BY place ASC, CAST(key AS BLOB) ASC", (kind,)).fetchall()

def cmp_list(errs, label, got, exp):
    if len(got) != len(exp): errs.append(f"{label} count mismatch: db={len(got)} old={len(exp)}")
    for i, (g, e) in enumerate(zip(got, exp)):
        if g[0] != e[0] or not json_eq(g[1], e[1]): errs.append(f"{label}[{i}] mismatch: db={g[0]!r} old={e[0]!r}")

def cmp_map(errs, label, got, exp):
    if set(got) != set(exp): errs.append(f"{label} keys mismatch: extra={sorted(set(got)-set(exp))[:3]} missing={sorted(set(exp)-set(got))[:3]}")
    for k in sorted(set(got) & set(exp)):
        if not json_eq(got[k], exp[k]): errs.append(f"{label}[{k!r}] value mismatch")

def compare_home(home_dir, db_path=None, after_import=False):
    home, db_file = pathlib.Path(home_dir), pathlib.Path(db_path or pathlib.Path(home_dir) / "nunchiro.db")
    notes, errs = [], []
    with tempfile.TemporaryDirectory() as tmp:
        try: con = open_copy(db_file, tmp)
        except Exception as e: return [f"open/header error: {e}"], notes, {}
        inv, projs = check_invariants(con, after_import, notes); errs.extend(inv)
        if errs: con.close(); return errs, notes, {}
        pmap = lambda kind: {projs[r["key"]]: jload(r["body"]) for r in ordered(con, kind) if r["key"] in projs or errs.append(f"{kind} unknown pid {r['key']}")}
        ledger = jload((home / "ledger.json").read_text("utf-8")) if (home / "ledger.json").exists() else {}
        db_tasks, exp_tasks = ordered(con, "task"), [(t.get("id"), t) for t in ledger.get("tasks", [])]
        cmp_list(errs, "ledger.tasks", [(r["key"], expand_task(jload(r["body"]), projs, errs)) for r in db_tasks], exp_tasks)
        for r, (_, t) in zip(db_tasks, exp_tasks):
            if t.get("place", "") == "" and r["project"] is not None: errs.append(f"task {r['key']} empty place has project")
            if t.get("place", "") and projs.get(r["project"]) != t["place"]: errs.append(f"task {r['key']} project mismatch")
        cmp_map(errs, "ledger.places", pmap("place"), ledger.get("places", {}))
        cmp_map(errs, "ledger.hosted", pmap("hosted"), {p: True for p in ledger.get("hosted", [])})
        cmp_map(errs, "ledger.take_state", {r["key"]: jload(r["body"]) for r in ordered(con, "take")}, ledger.get("take_state", {}))
        db_led = {r["key"]: jload(r["body"]) for r in ordered(con, "ledger")}
        cmp_map(errs, "ledger.other", db_led, {k: v for k, v in ledger.items() if k not in {"tasks", "places", "hosted", "take_state", "owed"}})
        if "owed" in db_led: errs.append("owed present in record kind='ledger'")
        db_owed = collections.Counter((r["id"], r["dest"], r["body"], r["due"], r["state"]) for r in con.execute("SELECT id, dest, body, due, state FROM to_send WHERE kind='legacy'"))
        exp_owed = collections.Counter((o["id"], o["to"], o["line"], o["at"], "waiting") for o in ledger.get("owed", []))
        if db_owed != exp_owed: errs.append(f"to_send(legacy) mismatch: db={sum(db_owed.values())} old={sum(exp_owed.values())}")
        board = jload((home / "board.json").read_text("utf-8")) if (home / "board.json").exists() else {}
        db_cards = ordered(con, "card")
        cmp_list(errs, "board.manual", [(r["key"], jload(r["body"])) for r in db_cards], [(c.get("id"), c) for c in board.get("manual", [])])
        if any(r["project"] is not None for r in db_cards): errs.append("card has non-NULL project")
        cmp_list(errs, "board.deleted", [(r["key"], jload(r["body"])) for r in ordered(con, "deleted")], [(f"{c.get('id')}@{i}", c) for i, c in enumerate(board.get("deleted", []))])
        for m in BOARD_MAPS: cmp_map(errs, f"board.{m}", {r["key"]: jload(r["body"]) for r in ordered(con, m)}, board.get(m, {}))
        cmp_map(errs, "board.other", {r["key"]: jload(r["body"]) for r in ordered(con, "board")}, {k: v for k, v in board.items() if k not in {"manual", "deleted", *BOARD_MAPS}})
        by_hash = {hashlib.sha256(p.encode("utf-8")).hexdigest(): pid for pid, p in projs.items()}
        exp_r, exp_p, exp_pkg, exp_raw = {}, {}, {}, {}
        for sub, is_road in (("roads", True), ("packages", False)):
            d = home / sub
            for f in (sorted(p for p in d.iterdir() if p.is_file()) if d.is_dir() else ()):
                raw, ok = f.read_bytes(), False
                try:
                    txt = raw.decode("utf-8"); parsed = jload(txt)
                    if is_road and f.name.endswith(".previous.json") and f.name[:-14] in by_hash: exp_p[by_hash[f.name[:-14]]] = (txt, parsed); ok = True
                    elif is_road and f.name.endswith(".json") and not f.name.endswith(".previous.json") and f.name[:-5] in by_hash: exp_r[by_hash[f.name[:-5]]] = (txt, parsed); ok = True
                    elif not is_road and f.name.endswith(".json") and f.name[:-5]: exp_pkg[f.name[:-5]] = (txt, parsed); ok = True
                except Exception: pass
                if not ok: exp_raw[f"{sub}/{f.name}"] = raw
        for kind, exp_d in (("road", exp_r), ("road_previous", exp_p), ("package", exp_pkg)):
            got = {r["key"]: r for r in ordered(con, kind)}
            if set(got) != set(exp_d): errs.append(f"{kind} keys mismatch")
            for k in sorted(set(got) & set(exp_d)):
                txt, parsed = exp_d[k]
                if kind == "package" and got[k]["project"] is not None: errs.append(f"package {k} has project")
                if after_import and got[k]["body"] != txt: errs.append(f"{kind}[{k}] not byte-for-byte equal")
                if not json_eq(jload(got[k]["body"]), parsed): errs.append(f"{kind}[{k}] JSON mismatch")
        db_lines = collections.defaultdict(list)
        for r in con.execute("SELECT source, place, why, bytes FROM line ORDER BY source ASC, place ASC"): db_lines[r["source"]].append(r)
        got_raw = {s: rows for s, rows in db_lines.items() if s != "task-archive.jsonl"}
        if set(got_raw) != set(exp_raw): errs.append("line fallback sources mismatch")
        for s in sorted(set(got_raw) & set(exp_raw)):
            if len(got_raw[s]) != 1 or got_raw[s][0]["place"] != 0 or got_raw[s][0]["bytes"] != exp_raw[s]: errs.append(f"line fallback mismatch: {s}")
        arch_rows, parts = db_lines.get("task-archive.jsonl", []), []
        for idx, r in enumerate(arch_rows):
            b, why = r["bytes"], r["why"]
            if b"\n" in b or why not in ("ok", "damaged", "tail") or (why == "tail" and idx != len(arch_rows) - 1): errs.append(f"bad archive row {idx}")
            if why != "tail":
                ok = False
                try: ok = isinstance(jload(b.decode("utf-8")), dict)
                except Exception: pass
                if why != ("ok" if ok else "damaged"): errs.append(f"archive row {idx} wrong why={why}")
            parts.append(b if why == "tail" else b + b"\n")
        if b"".join(parts) != ((home / "task-archive.jsonl").read_bytes() if (home / "task-archive.jsonl").exists() else b""): errs.append("task-archive.jsonl mismatch")
        counts = {t: con.execute(f"SELECT COUNT(*) FROM {t}").fetchone()[0] for t in ("record", "line", "to_send")}
        con.close()
    return errs, notes, counts

SCHEMA_SQL = "CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL) STRICT;CREATE TABLE project(id TEXT PRIMARY KEY,kind TEXT NOT NULL,path TEXT UNIQUE,last_path TEXT NOT NULL) STRICT;CREATE TABLE record(kind TEXT NOT NULL,key TEXT NOT NULL,place INTEGER NOT NULL,project TEXT REFERENCES project(id),body TEXT NOT NULL,n INTEGER NOT NULL,PRIMARY KEY(kind,key)) STRICT;CREATE TABLE line(source TEXT NOT NULL,place INTEGER NOT NULL,why TEXT NOT NULL,project TEXT REFERENCES project(id),bytes BLOB NOT NULL,PRIMARY KEY(source,place)) STRICT;CREATE TABLE save(id INTEGER PRIMARY KEY,at INTEGER NOT NULL,who TEXT NOT NULL,started TEXT NOT NULL,why TEXT,app TEXT NOT NULL,token TEXT NOT NULL) STRICT;CREATE TABLE change(n INTEGER PRIMARY KEY,save INTEGER NOT NULL REFERENCES save(id),kind TEXT NOT NULL,key TEXT NOT NULL,was TEXT,now TEXT,stays INTEGER) STRICT;CREATE TABLE words(n INTEGER PRIMARY KEY,save INTEGER NOT NULL,at INTEGER NOT NULL,who TEXT NOT NULL,session TEXT,whose TEXT NOT NULL,kind TEXT NOT NULL,key TEXT NOT NULL,part TEXT NOT NULL,text TEXT NOT NULL,heard INTEGER NOT NULL,outside TEXT) STRICT;CREATE TABLE to_send(id TEXT PRIMARY KEY,kind TEXT NOT NULL,dest TEXT NOT NULL,body TEXT NOT NULL,due INTEGER NOT NULL,state TEXT NOT NULL,save INTEGER NOT NULL) STRICT;"

def build_fixture(home):
    home = pathlib.Path(home); (home / "roads").mkdir(parents=True, exist_ok=True); (home / "packages").mkdir(exist_ok=True)
    projs = [("p0", "home", "/work/home"), ("p1", "folder", "/work/alpha"), ("p2", "folder", "/work/beta"), ("p3", "folder", "/work/gamma")]
    pid_of = {p: pid for pid, _, p in projs}
    tasks = []
    for i in range(60):
        pp = "" if i == 0 else projs[i % 4][2]
        t = {"id": f"t{i:03d}", "title": "same task text" if i in (1, 2) else f"Task {i}", "place": pp, "worktrees": [] if not pp else [f"{pp}/wt-{i}"], "seats": [] if not pp else [{"id": f"s{i}", "worktree": f"{pp}/wt-{i}"}]}
        if pp and i % 3 == 0: t["ready"] = {"worktree": f"{pp}/wt-{i}"}
        if i % 5 == 0: t["x_unknown_task"] = {"v": i, "flag": True}
        tasks.append(t)
    places = {p: {"lead": f"bot-{pid}", "x_place": pid} for pid, _, p in projs}
    take = {f"sess-{i:02d}": {"step": i, "active": i % 2 == 0} for i in range(12)}
    owed = [{"id": f"ow-{i}", "to": "lead-1", "line": "dup reminder" if i in (1, 2) else f"msg {i}", "at": 1700000000 + i} for i in range(8)]
    ledger = {"version": 3, "next": 61, "classic_migrated": True, "defaults_v3_migrated": True, "x_ledger_future": ["keep", 1], "tasks": tasks, "places": places, "hosted": [projs[1][2], projs[2][2]], "take_state": take, "owed": owed}
    (home / "ledger.json").write_text(json.dumps(ledger, indent=2), "utf-8")
    manual = [{"id": f"c{i:03d}", "text": "equal card text" if i in (3, 4) else f"Card {i}", "x_card": i} for i in range(40)]
    deleted = [{"id": f"d{i:02d}", "text": "equal deleted" if i in (1, 2) else f"Del {i}"} for i in range(10)]
    board = {"version": 2, "x_board_macs": ["mac-a", "mac-b"], "manual": manual, "deleted": deleted, **{m: {f"{m}-{i}": {"v": i, "ok": True} for i in range(10)} for m in BOARD_MAPS}}
    (home / "board.json").write_text(json.dumps(board, indent=2), "utf-8")
    roads, prevs, pkgs = {}, {}, {}
    for pid, _, pp in projs:
        h = hashlib.sha256(pp.encode("utf-8")).hexdigest()
        rt = json.dumps({"project": pp, "steps": [1, 2], "x_road": pid}); (home / "roads" / f"{h}.json").write_text(rt, "utf-8"); roads[pid] = rt
        if pid != "p3": pt = json.dumps({"project": pp, "prev": True}); (home / "roads" / f"{h}.previous.json").write_text(pt, "utf-8"); prevs[pid] = pt
    (home / "roads" / "unknown-hash.json").write_bytes(b'{"orphan":true}\n')
    for i in range(10): tk = f"t{i:03d}"; pt = json.dumps({"task": tk, "files": [f"f{i}.txt"], "x_pkg": i}); (home / "packages" / f"{tk}.json").write_text(pt, "utf-8"); pkgs[tk] = pt
    (home / "packages" / "bad.json").write_bytes(b"{not-json\n")
    arch = [("ok", "p1", json.dumps({"id": "a0", "text": "same archive line", "place": "/work/alpha"}).encode()), ("ok", "p1", json.dumps({"id": "a0", "text": "same archive line", "place": "/work/alpha"}).encode()), ("ok", "p2", (json.dumps({"id": "a2", "place": "/work/beta"}) + "\r").encode()), ("damaged", None, b"\xff\xfe not utf8"), ("tail", None, b'{"id":"a4","incomplete":true')]
    (home / "task-archive.jsonl").write_bytes(b"".join(b if w == "tail" else b + b"\n" for w, _, b in arch))
    db = home / "nunchiro.db"; con = sqlite3.connect(db)
    con.executescript(f"PRAGMA page_size={PAGE_SIZE}; PRAGMA encoding='UTF-8'; PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF; PRAGMA application_id={APP_ID}; PRAGMA user_version={SCHEMA_VER}; PRAGMA foreign_keys=ON;{SCHEMA_SQL}")
    con.executemany("INSERT INTO meta VALUES(?,?)", [("store", "store-test-1"), ("head", "0"), ("save", "0"), ("complete_from", "1"), ("settled", "0")])
    con.executemany("INSERT INTO project VALUES(?,?,?,?)", [(pid, k, p, p) for pid, k, p in projs])
    def shrink(t):
        out = dict(t)
        if out.get("place") in pid_of:
            pid, pp = pid_of[out["place"]], out["place"]
            rep = lambda s: s.replace(pp, f"project:{pid}", 1) if s.startswith(pp) else s
            out.update(place=f"project:{pid}", worktrees=[rep(w) for w in out["worktrees"]], seats=[dict(s, worktree=rep(s["worktree"])) for s in out["seats"]])
            if "ready" in out: out["ready"] = dict(out["ready"], worktree=rep(out["ready"]["worktree"]))
        return json.dumps(out)
    recs = [("task", t["id"], i * 10, pid_of.get(t["place"]), shrink(t), 0) for i, t in enumerate(tasks)] + [("place", pid_of[p], 0, pid_of[p], json.dumps(v), 0) for p, v in places.items()] + [("hosted", pid_of[p], 0, pid_of[p], "true", 0) for p in ledger["hosted"]] + [("take", k, 0, None, json.dumps(v), 0) for k, v in take.items()] + [("ledger", k, 0, None, json.dumps(v), 0) for k, v in ledger.items() if k not in {"tasks", "places", "hosted", "take_state", "owed"}] + [("card", c["id"], 15 if i in (3, 4) else i * 5, None, json.dumps(c), 0) for i, c in enumerate(manual)] + [("deleted", f"{c['id']}@{i}", i, None, json.dumps(c), 0) for i, c in enumerate(deleted)] + [(m, k, 0, None, json.dumps(v), 0) for m in BOARD_MAPS for k, v in board[m].items()] + [("board", k, 0, None, json.dumps(v), 0) for k, v in board.items() if k not in {"manual", "deleted", *BOARD_MAPS}] + [("road", pid, 0, pid, txt, 0) for pid, txt in roads.items()] + [("road_previous", pid, 0, pid, txt, 0) for pid, txt in prevs.items()] + [("package", tk, 0, None, txt, 0) for tk, txt in pkgs.items()]
    con.executemany("INSERT INTO record VALUES(?,?,?,?,?,?)", recs)
    con.executemany("INSERT INTO to_send VALUES(?,?,?,?,?,?,?)", [(o["id"], "legacy", o["to"], o["line"], o["at"], "waiting", 0) for o in owed])
    for i, (w, pid, b) in enumerate(arch): con.execute("INSERT INTO line VALUES('task-archive.jsonl',?,?,?,?)", (i, w, pid, b))
    con.executemany("INSERT INTO line VALUES(?,0,?,NULL,?)", [("roads/unknown-hash.json", "ok", b'{"orphan":true}\n'), ("packages/bad.json", "damaged", b"{not-json\n")])
    con.commit(); con.close(); return db

def selftest():
    with tempfile.TemporaryDirectory() as root:
        root = pathlib.Path(root); home = root / "home"; db0 = build_fixture(home)
        errs, _, counts = compare_home(home, db0, after_import=True)
        assert not errs and counts["record"] >= 190, f"clean failed: {errs} {counts}"
        db_wal = root / "wal.db"; shutil.copy2(db0, db_wal)
        wcon = sqlite3.connect(db_wal); wcon.execute("PRAGMA synchronous=OFF"); wcon.execute("PRAGMA wal_autocheckpoint=0")
        wcon.executescript("UPDATE project SET path=NULL WHERE id='p3'; UPDATE meta SET value='2' WHERE key='head'; UPDATE meta SET value='1' WHERE key='save'; INSERT INTO save VALUES(1,1700000100,'user','button',NULL,'dev','tok-1'); INSERT INTO change VALUES(1,1,'task','t001',NULL,NULL,1); INSERT INTO words VALUES(2,1,1700000101,'user','s1','owner','task','t001','note','ship it',1,NULL); UPDATE record SET n=1 WHERE kind='task' AND key='t001';")
        wcon.commit(); errs, notes, _ = compare_home(home, db_wal, after_import=False); wcon.close()
        assert not errs and any("path=NULL" in n for n in notes), f"live WAL/history failed: {errs} {notes}"
        cases = [
            ("field_gone", "UPDATE record SET body=json_remove(body,'$.title') WHERE kind='task' AND key='t005'"),
            ("task_order", "UPDATE record SET place=999 WHERE kind='task' AND key='t001'; UPDATE record SET place=1 WHERE kind='task' AND key='t002'"),
            ("card_order", "UPDATE record SET place=999 WHERE kind='card' AND key='c001'"),
            ("archive_order", "UPDATE line SET place=99 WHERE source='task-archive.jsonl' AND place=0; UPDATE line SET place=0 WHERE source='task-archive.jsonl' AND place=2; UPDATE line SET place=2 WHERE source='task-archive.jsonl' AND place=99"),
            ("unknown_top_gone", "DELETE FROM record WHERE kind='board' AND key='x_board_macs'"),
            ("unknown_body_gone", "UPDATE record SET body=json_remove(body,'$.x_unknown_task') WHERE kind='task' AND key='t005'"),
            ("dup_archive_merged", "DELETE FROM line WHERE source='task-archive.jsonl' AND place=1"),
            ("dup_owed_merged", "DELETE FROM to_send WHERE id='ow-2'"),
            ("dup_card_merged", "DELETE FROM record WHERE kind='card' AND key='c004'"),
            ("unknown_kind", "INSERT INTO record VALUES('mystery','k',0,NULL,'{}',0)"),
            ("unknown_project_ref", "UPDATE record SET body=json_set(body,'$.place','project:nope') WHERE kind='task' AND key='t001'"),
            ("bad_app_id", "PRAGMA application_id=1234"),
            ("seq_gap", "UPDATE meta SET value='3' WHERE key='head'; UPDATE meta SET value='1' WHERE key='save'; INSERT INTO save VALUES(1,1,'user','button',NULL,'dev','t'); INSERT INTO change VALUES(1,1,'task','t001',NULL,NULL,1); INSERT INTO change VALUES(3,1,'task','t002',NULL,NULL,1); UPDATE record SET n=1 WHERE kind='task' AND key='t001'; UPDATE record SET n=3 WHERE kind='task' AND key='t002'"),
            ("seq_overlap", "UPDATE meta SET value='1' WHERE key='head'; UPDATE meta SET value='1' WHERE key='save'; INSERT INTO save VALUES(1,1,'user','button',NULL,'dev','t'); INSERT INTO change VALUES(1,1,'task','t001',NULL,NULL,1); INSERT INTO words VALUES(1,1,2,'user',NULL,'owner','task','t001','note','hi',1,NULL); UPDATE record SET n=1 WHERE kind='task' AND key='t001'"),
            ("road_bytes_changed", "UPDATE record SET body=body || ' ' WHERE kind='road' AND key='p1'"),
        ]
        for name, sql in cases:
            bad = root / f"bad-{name}.db"; shutil.copy2(db0, bad)
            c = sqlite3.connect(bad); c.execute("PRAGMA synchronous=OFF"); c.executescript(sql); c.commit(); c.close()
            assert compare_home(home, bad, after_import=(name not in {"seq_gap", "seq_overlap"}))[0], f"{name} passed!"
        print(f"SELFTEST PASS: {counts} + live-WAL/history/path-NULL + {len(cases)}/{len(cases)} made-loss checks caught")

def main():
    p = argparse.ArgumentParser(description="Independent Nunchiro SQLite store reader (TABLES.md)")
    sub = p.add_subparsers(dest="cmd"); c = sub.add_parser("compare"); c.add_argument("home"); c.add_argument("--db"); c.add_argument("--after-import", action="store_true"); sub.add_parser("selftest")
    args = p.parse_args()
    if args.cmd == "compare":
        errs, notes, counts = compare_home(args.home, args.db, args.after_import)
        for n in notes: print(f"NOTE: {n}")
        if errs:
            for e in errs: print(f"FAIL: {e}", file=sys.stderr)
            sys.exit(1)
        print(f"PASS: {counts}")
    else: selftest()

if __name__ == "__main__": main()
