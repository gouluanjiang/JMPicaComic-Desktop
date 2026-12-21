"""Linux CI only. Report Python/SQLite high-water RSS without network or real data."""
import json
from pathlib import Path
import resource
import tempfile
import time

import monitor
from replica import DAY, connect, dispatch, get, next_job, pair_db, require, scan
from test_replica import PAIR, policy, page


def run():
    require(monitor.private("10.0.0.1"))
    with tempfile.TemporaryDirectory() as folder:
        db = connect(Path(folder) / "synthetic.db")
        pair_db(db, PAIR)
        epoch = "f" * 64
        start = time.process_time()
        dispatch(db, "begin", dict(id=epoch, pair=PAIR, count=40000, following=1, policy=1))
        for offset in range(0, 40000, 80):
            rows = [policy(f"Artist {i//2}", alias=f"Artist {i//2} alt",
                           source="JM" if i % 2 == 0 else "Pica") for i in range(offset, offset + 80)]
            dispatch(db, "put", dict(id=epoch, offset=offset, rows=rows))
        dispatch(db, "commit", dict(id=epoch), now=0)
        install_cpu = time.process_time() - start
        require(get(db, "active") == epoch)
        count, end = db.execute("SELECT count(*),max(due) FROM jobs").fetchone()
        require(count == 40000 and DAY - 5 <= end < DAY)
        job = next_job(db, 0)
        require(job["source"] == "JM")
        scan(db, job, lambda *_: page("9"), lambda: True, lambda: 0)
        # Fixed-size writes, no catalog-sized Python lists or JSON snapshots.
        example = page("99")["works"][0]
        example["description"] = "x" * 384
        for offset in range(0, 500000, 500):
            with db:
                db.executemany("INSERT INTO catalog VALUES(?,?,?)",
                    (("JM", str(i), json.dumps({**example, "workId": str(i)}))
                     for i in range(offset + 100, offset + 600)))
        require(db.execute("SELECT count(*) FROM catalog").fetchone()[0] == 500001)
        peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / 1024
        disk = sum(p.stat().st_size for p in Path(folder).iterdir()) / 1024**2
        print(f"Synthetic jobs={count} rows=500001 python_peak_mib={peak:.1f} "
              f"sqlite_disk_mib={disk:.1f} plan_cpu_seconds={install_cpu:.2f}", flush=True)
        db.close()
        require(peak < 48)


if __name__ == "__main__":
    run()
