"""Loopback only. Driven by the Linux desktop-to-replica integration test."""
import sys
from monitor import Server, Endpoint
from replica import connect, get, next_job, pair_db, scan
from test_replica import page

if __name__ == "__main__":
    with Server(("127.0.0.1", 0), Endpoint) as server:
        server.client_ip = "127.0.0.1"
        server.authorization = b"Bearer " + b"7" * 64
        db = server.db = connect(":memory:")
        pair_db(db, sys.stdin.readline().strip())
        print(server.server_port, flush=True)
        server.timeout = 10
        for _ in range(3):  # begin / put / commit
            server.handle_request()
        assert get(db, "active")
        stamp = db.execute("SELECT min(due) FROM jobs").fetchone()[0]
        job = next_job(db, stamp)
        assert job["author"] == "Artist" and job["source"] == "JM"
        scan(db, job, lambda *_: page("10"), lambda: True, lambda: stamp)
        job = db.execute("SELECT * FROM jobs WHERE source='JM'").fetchone()
        scan(db, job, lambda *_: page("11", "10"), lambda: True, lambda: stamp + 1)
        for _ in range(2):  # pull / ack
            server.handle_request()
        assert not db.execute("SELECT count(*) FROM pending").fetchone()[0]
        db.close()
