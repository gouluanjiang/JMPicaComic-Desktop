"""Single-tenant, metadata-only replica. SQLite is the durable queue."""
import hashlib
import json
import secrets
import sqlite3
import time

DAY = 86400
LIMIT = 40_000  # two sources times the union of both 10k following lists


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def require(condition):
    if not condition:
        raise ValueError("invalid request or stale revision")


def identifier(value):
    return isinstance(value, str) and len(value) == 64 and all(c in "0123456789abcdef" for c in value)


def connect(path):
    db = sqlite3.connect(path, timeout=12)
    db.row_factory = sqlite3.Row
    db.executescript("""
        PRAGMA journal_mode=WAL;
        PRAGMA synchronous=FULL;
        PRAGMA wal_autocheckpoint=128;
        PRAGMA journal_size_limit=4194304;
        PRAGMA cache_size=-1024;
        PRAGMA temp_store=FILE;
        PRAGMA max_page_count=786432;
        CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY,v TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS staging(
          pos INTEGER PRIMARY KEY,source TEXT,author TEXT,doc TEXT,UNIQUE(source,author));
        CREATE TABLE IF NOT EXISTS jobs(
          source TEXT,author TEXT,query TEXT,doc TEXT,epoch TEXT,due INTEGER,
          head TEXT,total INTEGER,full_at INTEGER,failures INTEGER DEFAULT 0,
          PRIMARY KEY(source,author,query));
        CREATE INDEX IF NOT EXISTS next_job ON jobs(source,due);
        CREATE TABLE IF NOT EXISTS seen(
          source TEXT,author TEXT,query TEXT,wid TEXT,matched INTEGER,
          PRIMARY KEY(source,author,query,wid),
          FOREIGN KEY(source,author,query) REFERENCES jobs ON DELETE CASCADE
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS active_match ON seen(source,wid) WHERE matched=1;
        CREATE TABLE IF NOT EXISTS catalog(
          source TEXT,wid TEXT,work TEXT,PRIMARY KEY(source,wid)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS pending(
          seq INTEGER PRIMARY KEY AUTOINCREMENT,source TEXT,wid TEXT,at INTEGER);
        CREATE TABLE IF NOT EXISTS digest(seq INTEGER PRIMARY KEY,at INTEGER,source TEXT,wid TEXT);
        CREATE TEMP TABLE IF NOT EXISTS incoming(wid TEXT PRIMARY KEY,work TEXT);
        PRAGMA foreign_keys=ON;
    """)
    return db


def get(db, key, default=None):
    row = db.execute("SELECT v FROM state WHERE k=?", (key,)).fetchone()
    return row[0] if row else default


def put(db, key, value):
    db.execute("INSERT OR REPLACE INTO state VALUES(?,?)", (key, str(value)))


def pair_db(db, pair):
    require(identifier(pair))
    with db:
        db.execute("BEGIN IMMEDIATE")
        if get(db, "pair") is None:
            put(db, "pair", pair)
            put(db, "instance", secrets.token_hex(16))
        require(get(db, "pair") == pair)


def begin(db, body):
    require(body["pair"] == get(db, "pair"))
    for field in ("following", "policy", "count"):
        require(type(body[field]) is int and 0 <= body[field] < 2**53)
    require(body["count"] <= LIMIT)
    if body["id"] == get(db, "active"):
        return {"installed": True}
    old = [int(get(db, f, -1)) for f in ("following", "policy")]
    revision = [body["following"], body["policy"]]
    require(revision != old and all(a >= b for a, b in zip(revision, old)))
    db.execute("DELETE FROM staging")
    put(db, "staging", compact(body))
    return {"installed": False}


def stage(db, body, plan):
    rows = body["rows"]
    require(0 < len(rows) <= 96 and 0 <= body["offset"] <= plan["count"] - len(rows))
    for pos, policy in enumerate(rows, body["offset"]):
        require(policy["source"] in ("JM", "Pica") and 0 < len(policy["author"]) <= 200)
        require(1 <= len(policy["queries"]) <= 4)
        require(all(isinstance(q, str) and 0 < len(q) <= 200 for q in policy["queries"]))
        require(len(set(policy["queries"])) == len(policy["queries"]))
        doc = compact(policy)
        require(len(doc.encode()) <= 480_000)
        db.execute("INSERT INTO staging VALUES(?,?,?,?)", (pos, policy["source"], policy["author"], doc))


def activate(db, plan, now):
    count = plan["count"]
    require(db.execute("SELECT count(*) FROM staging").fetchone()[0] == count)
    for row in db.execute("SELECT * FROM staging ORDER BY pos"):
        policy = json.loads(row["doc"])
        for index, query in enumerate(policy["queries"]):
            # Interleave sources and spread initial baselines across one day.
            due = now + int(DAY * (row["pos"] + index / len(policy["queries"])) / count)
            db.execute("""INSERT INTO jobs(source,author,query,doc,epoch,due) VALUES(?,?,?,?,?,?)
                          ON CONFLICT(source,author,query) DO UPDATE SET
                          epoch=excluded.epoch,doc=excluded.doc""",
                       (row["source"], row["author"], query, row["doc"], plan["id"], due))
    db.execute("DELETE FROM jobs WHERE epoch<>?", (plan["id"],))
    # A removal revokes future delivery for that query. Shared works survive
    # through any other active matching query. Preserve historical dedup IDs.
    removed = db.execute("""DELETE FROM pending WHERE NOT EXISTS (
        SELECT 1 FROM seen s WHERE s.source=pending.source AND s.wid=pending.wid AND s.matched=1)""")
    if removed.rowcount:
        put(db, "until", 0)
    db.execute("""DELETE FROM digest WHERE NOT EXISTS (
        SELECT 1 FROM seen s WHERE s.source=digest.source AND s.wid=digest.wid AND s.matched=1)""")
    db.execute("DELETE FROM staging")
    db.execute("DELETE FROM state WHERE k='staging'")
    put(db, "active", plan["id"])
    for field in ("policy", "following"):
        put(db, field, plan[field])


def pull(db, body):
    # Freeze one high-water mark across network failures and desktop restarts.
    # Events arriving later belong to the next launch.
    until = int(get(db, "until", 0))
    if not until:
        total = 0
        for seq, length in db.execute("""SELECT seq,length(cast(work AS blob))
                FROM pending JOIN catalog USING(source,wid) ORDER BY seq LIMIT 50000"""):
            if total + length > 100 * 1024**2:
                break
            total += length
            until = seq
        put(db, "until", until)
        put(db, "batch", hashlib.sha256(f"{get(db, 'instance')}-{until}".encode()).hexdigest())
    require(body["until"] in (0, until) and 0 <= body["after"] <= until)
    events, size, last = [], 0, 0
    for seq, at, work in db.execute("""SELECT seq,at,work FROM pending JOIN catalog USING(source,wid)
            WHERE seq>? AND seq<=? ORDER BY seq LIMIT 100""", (body["after"], until)):
        size += len(work.encode())
        if size > 3 * 1024**2:
            break
        events.append({"at": at, "work": json.loads(work)})
        last = seq
    require(not until or events)
    return {"until": until, "next": last, "batch": get(db, "batch"), "events": events}


def dispatch(db, endpoint, body, now=None):
    require(identifier(body["id"]))
    result = {"ok": True}
    with db:
        db.execute("BEGIN IMMEDIATE")
        if endpoint == "begin":
            result.update(begin(db, body))
        elif endpoint in ("put", "commit"):
            plan = json.loads(get(db, "staging", "{}"))
            require(plan["id"] == body["id"])
            if endpoint == "put":
                stage(db, body, plan)
            else:
                activate(db, plan, int(time.time() if now is None else now))
        else:
            require(body["id"] == get(db, "active"))
            if endpoint == "pull":
                result.update(pull(db, body))
            elif endpoint == "ack":
                require(body["batch"] == get(db, "batch"))
                require(0 < body["until"] == int(get(db, "until", 0)))
                db.execute("DELETE FROM pending WHERE seq<=?", (body["until"],))
                put(db, "until", 0)
            else:
                raise ValueError("unknown endpoint")
    return result


def next_job(db, now):
    candidates = []
    for source in ("JM", "Pica"):
        if int(get(db, "pause:" + source, 0)) > now:
            continue
        row = db.execute("""SELECT * FROM jobs WHERE source=? AND due<=?
                         ORDER BY due LIMIT 1""", (source, now)).fetchone()
        if row:
            candidates.append(row)
    return min(candidates, key=lambda j: j["due"], default=None)


def defer(db, job, now):
    # Source errors do not constitute an empty result. Slow down the entire
    # source even if another job is overdue (expired session, rate limits).
    with db:
        db.execute("BEGIN IMMEDIATE")
        if get(db, "active") != job["epoch"]:
            return
        source = job["source"]
        count = min(6, int(get(db, "errors:" + source, 0)) + 1)
        put(db, "errors:" + source, count)
        put(db, "pause:" + source, now + min(3600, 60 * 2**count))
        db.execute("""UPDATE jobs SET due=?,failures=failures+1
                    WHERE source=? AND author=? AND query=?""",
                   (now + min(6*3600, 900 * 2**min(5, job["failures"])),
                    source, job["author"], job["query"]))


class Interrupted(Exception):
    """Resource pressure or local policy change. No negative evidence."""


def scan(db, job, request, healthy, clock=time.time):
    """Stage pages on disk and commit only a verified boundary or full query."""
    key = (job["source"], job["author"], job["query"])
    prior = json.loads(job["head"] or "[]")
    anchored = bool(prior) and job["total"] is not None and clock() - job["full_at"] < 7 * DAY
    head, matched, prefix = [], 0, 0
    with db:
        db.execute("DELETE FROM incoming")
    policy = json.loads(job["doc"])
    for page in range(1, 1001):
        if not healthy() or get(db, "active") != job["epoch"]:
            raise Interrupted
        result = request(policy, job["query"], page)
        ids, total, complete = result["ids"], result["total"], result["complete"]
        require(type(complete) is bool and len(ids) <= 1000)
        require(ids or (page == 1 and total == 0 and complete))
        works = {work["workId"]: compact(work) for work in result["works"]}
        require(set(works).issubset(ids))
        head.extend(ids[:20-len(head)])
        with db:
            for wid in ids:
                if anchored:
                    known = db.execute("""SELECT 1 FROM seen
                        WHERE source=? AND author=? AND query=? AND wid=?""", (*key, wid)).fetchone()
                    if matched == len(prior):
                        anchored = bool(known)
                    elif wid == prior[matched]:
                        matched += 1
                    elif not matched and not known:
                        prefix += 1
                    else:
                        anchored = False
                db.execute("INSERT INTO incoming VALUES(?,?)", (wid, works.get(wid)))
        if complete or (anchored and matched == len(prior) and total == job["total"] + prefix):
            break
    else:
        raise ValueError("page budget exhausted")
    if not healthy():
        raise Interrupted
    now = int(clock())
    with db:
        db.execute("BEGIN IMMEDIATE")
        if get(db, "active") != job["epoch"]:
            raise Interrupted
        for wid, work in db.execute("SELECT wid,work FROM incoming WHERE work IS NOT NULL"):
            inserted = db.execute("INSERT OR IGNORE INTO catalog VALUES(?,?,?)", (key[0], wid, work))
            if not inserted.rowcount:
                continue
            # Changing aliases or credit rules must not announce historical hits.
            known = db.execute("""SELECT 1 FROM seen WHERE source=? AND author=?
                AND query=? AND wid=?""", (*key, wid)).fetchone()
            if job["head"] is not None and not known:
                seq = db.execute("INSERT INTO pending(source,wid,at) VALUES(?,?,?)",
                                 (key[0], wid, now * 1000)).lastrowid
                db.execute("INSERT INTO digest VALUES(?,?,?,?)", (seq, now, key[0], wid))
        db.execute("INSERT OR REPLACE INTO seen SELECT ?,?,?,wid,work IS NOT NULL FROM incoming", key)
        db.execute("""UPDATE jobs SET head=?,total=?,full_at=?,due=?,failures=0
            WHERE source=? AND author=? AND query=?""",
                   (compact(head), total, now if complete else job["full_at"], now + DAY, *key))
        put(db, "errors:" + key[0], 0)
        db.execute("DELETE FROM incoming")


def daily(db, now, hour, send):
    # One local private Bark call, counts only. PC acknowledgement is independent.
    day, elapsed = divmod(now + 8 * 3600, DAY)
    if elapsed < hour * 3600 or get(db, "day") == str(day):
        return
    count, end = db.execute("SELECT count(*),max(seq) FROM digest").fetchone()
    failed = db.execute("SELECT count(*) FROM jobs WHERE failures>0").fetchone()[0]
    if (count or failed) and not send(count, failed):
        return
    with db:
        db.execute("DELETE FROM digest WHERE seq<=?", (end or 0,))
        put(db, "day", day)
