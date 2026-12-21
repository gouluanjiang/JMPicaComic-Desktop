# Optional private author monitor

This directory is an opt-in single-desktop experiment. Nothing installs or enables it. The public application retains local checks and special follows. This service has no library, inventory, task, download, deletion, desktop vault or publication API. The existing production switch is unchanged.

## What syncs

The desktop owns the JM and Pica follow set, query spellings, verified aliases, reviewed exact credits and relevant per-work corrections. It projects the same union of authors across both sources as the local author catalog. The two account identities must match the configured pair. Broad and placeholder searches remain blocked. Only a complete, current snapshot can replace the schedule. An empty newer list revokes every job. Historical work IDs remain available for deduplication. Removing a job invalidates its pending deliveries unless another query still owns the work.

At application launch the desktop sends the policy snapshot first, then drains one fixed batch of additions. It retries a failed sync while the application is running. Follow edits trigger a refresh after a short delay. Policy file changes are checked every 90 seconds. The desktop acknowledges only after a durable write or local deduplication. It validates current authors, skips known IDs, preserves richer local data and uses one scan receipt for the new IDs. An empty pull leaves the previous badges intact. An import covers only the authors with accepted additions. It leaves local scan ranges untouched. A maximum of 50,000 additions or about 100 MiB is frozen per launch. Larger backlogs continue at the next launch.

Jobs are staggered across 24 hours. A query starts with a silent baseline, including after a new spelling is introduced. Verified matching listing metadata is stored without media. The reader reuses the native JM/Pica author client and pagination checks, drops cover descriptors after every page and never fetches covers. A verified ordered head, known tail on the boundary page and exact count delta allow early completion. A weekly full traversal checks the tail. Error or pressure keeps the last successful query intact. Interrupted queries restart at page one. Failed sources back off independently. A daily private Bark message carries only counts of newly matched IDs and queries awaiting retry. The local desktop may already know some of those IDs.

## Resource policy

| Budget | Soft memory | Hard memory | Single-core CPU quota |
| --- | ---: | ---: | ---: |
| workbenchjobs.slice for all opt-in jobs | 104 MiB | 128 MiB | 20% |
| private-monitor.service including the reader | 48 MiB | 72 MiB | 10% |

Keep VPN, existing push and network monitoring outside this slice. Other optional automation has 56 MiB and 10 percentage points of quota available even when this job reaches its caps. These are ceilings. No physical RAM is reserved. The scanner yields below 160 MiB of available memory or 2 GiB free disk, or above 1.0 one-minute load. It uses one page at a time, at least two seconds between starts, a bounded response, SQLite on disk and a 1 MiB page cache per connection. At two seconds per request the theoretical maximum is 43,200 pages/day before latency, retries or pauses. A 10,000-author local limit makes no daily completion guarantee. Watch overdue jobs before raising capacity.

## Private configuration contract

Obtain separate permission before activating, binding a port or transferring any user data. Do not put configuration, credentials, database files or logs in Git. Use a dedicated, owner-readable local file and a protected WireGuard route between the specified private IPv4 addresses. The HTTP service relies on the tunnel for encryption. Restrict the service port to the paired desktop peer on that interface in the host firewall as well. Never forward this port publicly or through a reverse proxy.

- Desktop process variable `JMPICA_PRIVATE_SYNC_CONFIG` names a protected JSON file. Fields are `address` (server tunnel IPv4), `localAddress` (desktop tunnel IPv4), `port` (integer above 1023), `token` (independent random 32-byte value in lowercase hex) and `accountKey` (the existing discovery pair ID). Leave the variable absent for ordinary users. No startup task is required.
- Server credential `/etc/private-monitor/sync.json` uses `bind`, `client`, `port`, `token`, `accountKey`, `dailyHour` (UTC+8, e.g. 21), `barkHost` (loopback or the host's own tunnel address), `barkPort` and `barkKey`. Only the local Bark POST /push endpoint is used. For a time-limited trial add `stopAt` as an absolute Unix timestamp in seconds. The server exits successfully at expiry and refuses to start again with that expired configuration. The separate VPS billing and destruction schedule is unaffected.
- Server credential `/etc/private-monitor/sessions.json` has two objects named `JM` and `Pica`. Each contains its own existing source `accountKey` and a separately authorized `secret` (session cookie or session token). The native helper verifies the restored account before searching. No password, interactive login or vault upload is implemented. Expired sessions require manual replacement. Both credential files should be root-only. The service receives read-only copies via systemd.
- Runtime files in `/opt/private-monitor` are `monitor.py`, `replica.py` and the matching Linux `private-monitor-page` executable built from package `workbench-accounts`. Use a system with Python 3.10+, cgroup v2 and systemd. Deploy both units together only after verifying the host's actual headroom. The service uses a private state directory under /var/lib. Allow space for the database, journal and temporary query staging. Never include CI fixtures in the deployment.

## Acceptance and rollback

Development branches under `codex/private-monitor-*` also produce a seven-day Linux x86-64 CI artifact containing only the helper, two runtime modules and both systemd units, with checksums. This artifact has no credentials or production settings. GitHub Actions uses synthetic identities, a loopback-only handshake, SQLite replay, simulated low-memory interruption, Linux process peaks and the existing desktop regressions. CI never reads production credentials or contacts the sources. The separate process peaks omit live TLS and concurrent host load.

Before enabling real data, agree on the full list or a pilot, retention, notification hour, network access, credential provisioning, costs and rollback. Check the existing VPN first. Observe memory.current, memory.events, CPU throttling, disk and VPN quality during a limited trial. Stop the monitor first if pressure or packet loss worsens. To return to standalone use, stop the service, remove its firewall exception, unset the process variable and restart the desktop. Revoke any issued tokens and sessions. Retain the private database for review until deletion is authorized. Already imported works remain in the local catalog.
