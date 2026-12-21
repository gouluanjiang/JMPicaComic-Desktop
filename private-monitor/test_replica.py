import http.client
import json
from pathlib import Path
import sqlite3
import tempfile
import threading
import unittest
from unittest.mock import patch

import monitor
from replica import (DAY, Interrupted, connect, daily, defer, dispatch, get, next_job,
                     pair_db, scan)


PAIR = "e" * 64


def policy(author="Artist", queries=None, alias=None, source="JM"):
    return {"source": source, "author": author, "queries": queries or [author],
            "verifiedAliases": [alias] if alias else [], "exactCredits": [],
            "queryFingerprint": "c" * 64}


def page(*ids, total=None, complete=True, skip=()):
    return {"ids": list(ids), "total": len(ids) if total is None else total, "complete": complete,
            "works": [{"source": "JM", "workId": x, "title": "Sample " + x, "authors": ["Artist"],
                       "description": None, "tags": [], "favorite": None,
                       "chapterCount": 1, "pageCount": 12, "coverAvailable": True}
                      for x in ids if x not in skip]}


class Cases(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "synthetic.db"
        self.reopen()
        self.addCleanup(lambda: self.db.close())
        self.time = 1_000_000
        self.install([policy()])

    def reopen(self):
        if hasattr(self, "db"):
            self.db.close()
        self.db = connect(self.path)
        pair_db(self.db, PAIR)

    def call(self, endpoint, **body):
        return dispatch(self.db, endpoint, {"id": self.epoch, **body}, self.time)

    def install(self, rows, rev=1):
        self.epoch = f"{rev:064x}"
        info = self.call("begin", count=len(rows), following=rev, policy=rev, pair=PAIR)
        if not info["installed"]:
            if rows:
                self.call("put", offset=0, rows=rows)
            self.call("commit")

    def perform(self, *pages, healthy=lambda: True):
        job = next_job(self.db, self.time)
        self.assertIsNotNone(job)
        used = []
        def request(_policy, _query, index):
            used.append(index)
            return pages[index - 1]
        scan(self.db, job, request, healthy, lambda: self.time)
        self.time += DAY
        return used

    def pull(self, after=0, until=0):
        return self.call("pull", after=after, until=until)

    def test_silent_baseline_and_replay_after_lost_response(self):
        self.perform(page("11", "10"))
        self.assertEqual(self.pull()["events"], [])
        self.perform(page("12", "11", "10"))
        first = self.pull()
        self.assertEqual([e["work"]["workId"] for e in first["events"]], ["12"])
        self.reopen()
        self.perform(page("13", "12", "11", "10"))
        self.assertEqual(self.pull(), first)
        with self.assertRaises(ValueError):
            self.call("ack", batch="wrong", until=first["until"])
        self.call("ack", batch=first["batch"], until=first["until"])
        self.assertEqual(self.pull()["events"][0]["work"]["workId"], "13")

    def test_no_false_removal_or_notification_on_alias_change(self):
        self.perform(page("11", "10", skip=("10",)))
        self.install([policy(alias="Alias")], 2)
        self.perform(page("11", "10"))
        self.assertEqual(self.pull()["events"], [])
        self.install([policy(queries=["New"], alias="Alias")], 3)
        self.perform(page("99"))
        self.assertEqual(self.pull()["events"], [])
        self.install([], 4)
        self.assertIsNone(next_job(self.db, self.time + DAY))
        self.assertEqual(self.db.execute("SELECT count(*) FROM catalog").fetchone()[0], 3)
        self.assertEqual(self.db.execute("SELECT count(*) FROM seen").fetchone()[0], 0)

    def test_unfollow_cancels_pending_digest_and_delivery(self):
        self.perform(page("17"))
        self.perform(page("18", "17"))
        self.assertEqual(len(self.pull()["events"]), 1)
        self.install([], 2)
        self.assertEqual(self.pull()["events"], [])
        self.assertEqual(self.db.execute("SELECT count(*) FROM digest").fetchone()[0], 0)

    def test_atomic_revision_and_account_gates(self):
        old = next_job(self.db, self.time)
        with self.assertRaises(ValueError):
            pair_db(self.db, "b" * 64)
        self.epoch = "a"*64
        self.call("begin", pair=PAIR, count=2, following=2, policy=1)
        self.call("put", offset=0, rows=[policy("New")])
        with self.assertRaises(ValueError):
            self.call("commit")
        self.assertEqual(get(self.db, "active"), old["epoch"])
        self.call("put", offset=1, rows=[policy("Other", source="Pica")])
        self.call("commit")
        with self.assertRaises(Interrupted):
            scan(self.db, old, lambda *_: self.fail(), lambda: True)
        self.assertIsNone(next_job(self.db, self.time - 1))
        self.assertEqual(self.db.execute("SELECT max(due)-min(due) FROM jobs").fetchone()[0], DAY // 2)
        with self.assertRaises(ValueError):
            self.install([], 1)

    def test_resource_stop_partial_failure_and_restart(self):
        checks = iter([True, False])
        with self.assertRaises(Interrupted):
            self.perform(page("10", total=2, complete=False), healthy=lambda: next(checks))
        self.assertIsNone(next_job(self.db, self.time)["head"])
        self.reopen()
        self.perform(page("10"))
        with self.assertRaises(sqlite3.IntegrityError):
            self.perform(page("11", total=2, complete=False), page("11", total=2))
        self.assertEqual(self.pull()["events"], [])
        job = next_job(self.db, self.time)
        defer(self.db, job, self.time)
        self.assertIsNone(next_job(self.db, self.time))
        self.time += DAY
        self.perform(page("11", "10"))
        self.assertEqual(len(self.pull()["events"]), 1)

    def test_incremental_prefix_requires_exact_total_and_weekly_audit(self):
        first = [str(i) for i in range(25)]
        self.perform(page(*first))
        short = page("26", *first[:20], total=26, complete=False)
        self.assertEqual(self.perform(short), [1])
        changed = page("26", *first[:20], total=27, complete=False)
        self.assertEqual(self.perform(changed, page(*first[20:], "27", total=27)), [1, 2])
        self.time += 7 * DAY
        self.assertEqual(self.perform(changed, page(*first[20:], "27", total=27)), [1, 2])

    def test_overlapping_queries_one_event_and_independent_daily_delivery(self):
        self.install([policy(queries=["Artist", "Alias"])], 2)
        for _ in range(2):
            self.perform(page("10"))
        for _ in range(2):
            self.perform(page("11", "10"))
        delivery = self.pull()
        self.assertEqual(len(delivery["events"]), 1)
        self.call("ack", batch=delivery["batch"], until=delivery["until"])
        calls = []
        for success in (False, True, True):
            daily(self.db, self.time, 0, lambda n, f: calls.append((n, f)) or success)
        self.assertEqual(calls, [(1, 0), (1, 0)])

    def test_multi_page_delivery(self):
        self.perform(page())
        self.perform(page(*map(str, range(1, 126))))
        first = self.pull()
        self.assertEqual(len(first["events"]), 100)
        rest = self.pull(first["next"], first["until"])
        self.assertEqual(rest["batch"], first["batch"])
        self.assertEqual(rest["next"], first["until"])
        self.assertEqual(len(rest["events"]), 25)

    def test_pressure_and_expiry_fail_closed(self):
        with monitor.Server(("127.0.0.1", 0), monitor.Endpoint) as server:
            server.deadline = 1
            with self.assertRaises(SystemExit) as stopped:
                server.service_actions()
            self.assertEqual(stopped.exception.code, 0)
        with patch.object(Path, "read_text", return_value="MemAvailable: 160000 kB"):
            self.assertFalse(monitor.healthy(self.path.parent))
        with patch.dict(monitor.os.environ, {"CI":"true"}):
            with self.assertRaises(ValueError):
                monitor.Reader(PAIR, self.path, self.path.parent)(policy(), "Artist", 1)

    def test_private_host_and_authenticated_loopback_protocol(self):
        self.assertFalse(monitor.private("0.0.0.0"))
        self.assertFalse(monitor.private("192.0.2.1"))
        self.assertTrue(monitor.private("10.0.0.1"))
        with monitor.Server(("127.0.0.1", 0), monitor.Endpoint) as server:
            server.client_ip = "127.0.0.1"
            server.authorization = b"Bearer synthetic"
            def serve():
                server.db = connect(self.path)
                try:
                    server.serve_forever(poll_interval=0.02)
                finally:
                    server.db.close()
            worker = threading.Thread(target=serve, daemon=True)
            worker.start()
            try:
                for auth, code in (("bad", 403), ("Bearer synthetic", 200)):
                    c = http.client.HTTPConnection(*server.server_address, timeout=3)
                    c.request("POST", "/v1/pull", json.dumps({"id": self.epoch, "after": 0, "until": 0}),
                              {"Authorization": auth})
                    response = c.getresponse()
                    self.assertEqual(response.status, code)
                    response.read()
                    c.close()
            finally:
                server.shutdown()
                worker.join()


if __name__ == "__main__":
    unittest.main()
