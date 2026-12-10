# Download behavior and authority review

Use `DEVELOPMENT_HANDOFF.md` and its linked gates for current authority. The initial 2026-09-08 staging review and later desktop reviews cover different scopes; this document grants no execution permission.

## Trigger

This gate applies before any change that can make the system do one or more of the following:

- perform a real JM/Pica manga/image download for execution rather than read-only validation;
- materialize downloaded media into a user library;
- promote command staging into the managed library;
- replace an existing version;
- mark a pending task completed based on download execution;
- physically delete files.

## Review scope and reusable evidence

Read the affected contract, implementation/tests and `upstream-source-reference.md` sections. Use `archive/desktop-development/V1_ADD_ONLY_DOWNLOAD_THAW_2026-09-08.md` for the initial staging review or the handoff's applicable desktop review.

Reuse evidence while its pins, contracts, behavior and authorized scope apply. Reopen affected upstream source for changed pins/protocols, newly adopted behavior or defects that undermine the review. A new session or unrelated documentation/UI edit does not trigger all three upstream reviews.

Authority expansion requires an explicit decision and review of the affected gates in that session. Code review and upstream completion semantics grant no live execution or state-transition authority.

## Upstream topics to check when affected

### JM

For affected JM behavior, check:

- API-domain and retry behavior;
- `/chapter`, `/chapter_view_template`, scramble ID, and block-number/image unscrambling rules;
- exact chapter/image enumeration behavior;
- image format handling and empty/corrupt response behavior;
- concurrency, pause/resume, retry, and partial-download behavior;
- upstream definition of chapter/download completion.

### Pica

For affected Pica behavior, check:

- authentication/token lifetime and refresh behavior;
- signed API request constants/headers;
- chapter and image pagination;
- file-server/path construction;
- retry/backoff and concurrency behavior;
- temporary-directory and finalization behavior;
- upstream definition of chapter/download completion.

### Cross-source reliability

Re-check the relevant patterns from `JMComic-Crawler-Python`, including bounded retry, domain failover, domain health/cooldown, and caching. Any adopted retry must preserve physical request accounting and checkpoint semantics.

## MangaMonitor-AI rules that upstream code must not weaken

Even when upstream implementation code is reused, the following remain independent MangaMonitor-AI requirements:

- exact current user approval generation remains authoritative;
- task revision, target hash, source namespace/site ID, and local file identity remain bound end to end;
- command output stays isolated under `commands/<command_id>` until a separate promotion gate permits otherwise;
- pre-existing destinations are not overwritten by staging execution;
- partial staging is not automatically deleted;
- source enumeration/pagination must be proven complete before completion can be claimed;
- all scheduled download work must be joined/completed before success;
- staged files must be verified against the exact manifest/proof chain;
- staging success does not imply inventory mutation;
- inventory verification does not imply task completion;
- task completion does not imply promotion/replacement/deletion;
- replacement and physical deletion require separate explicit authority;
- source/network/auth failures do not prove a work unavailable;
- `production_enabled=false` remains closed until explicit acceptance is complete.

## Verification and acceptance

Implement within the reviewed scope, updating meaningful regressions for changed behavior. Run affected checks and required CI under `AGENTS.md`; do not repeat unchanged validation stages.

Live checks require applicable authorization and local execution. Preserve each gate's staging/proof and human-acceptance prerequisites; synthetic tests do not satisfy them. Inventory, promotion, replacement and deletion remain separately gated; production requires explicit final acceptance.

Missing approval or integrity evidence blocks the affected real action. Identify the gap and continue independent authorized work.

## 2026-09-30 maintenance review

The approved audit batch adds explicit abandon and separate task-staging cleanup actions, not automatic deletion on failure. Cleanup requires the selected abandoned task, current root and command identity, isolated staging lock, and an allowlist proved by validated command/checkpoint metadata; unknown files, unknown directories and links stop cleanup. No final library ZIP is opened or removed. Failure keeps the task available for diagnosis. Implementing these controls does not authorize running them on a user's real files.

Worker supervision does not auto-resume a failed task. Resume-all preserves current source/account/generation and submits bounded batches; a changed context stops the sequence. Pause messaging reflects in-flight final-save work. Existing source protocol pins and image concurrency are unchanged.

The archive optimization retains all full-file hash/identity boundaries and caches only a validated layout tied to the exact manifest and file proof. A changed file, receipt or cold process requires validation. Synthetic counters, tamper cases and isolated cleanup tests are required in CI; no live manga download or deletion is part of this maintenance verification.

## 2026-10-01 tag whitespace review

The authorized generic follow-up changes only fresh tag metadata at the shared
download preparation boundary. Whitespace controls become separators before plan
and approval hashes are computed; unchanged strict validation checks original
character bounds and still rejects non-whitespace controls. Existing task reads,
bindings, source/credential boundaries, request accounting, image enumeration,
staging, promotion, replacement and deletion are unchanged. Prior protocol pins
and executor reviews remain applicable. Tests are synthetic and do not authorize
or perform real source requests or media downloads; no persisted migration occurs.

## 2026-10-01 explicit library recycle review

The user approved a local-cover delete action with native confirmation and
recoverable Windows Recycle Bin semantics. See
[the batch contract](archive/desktop-development/LIBRARY_BROWSING_FOLLOWUPS_2026-10-01.md#recycle-only-boundary).
The selected root/generation/item/revision and verified archive identity remain
authoritative through confirmation. This is not automatic download cleanup,
replacement, directory deletion, or permission to delete real books for tests.

New download admission shares a read/exclusive gate with the recycle command.
Active source preparation, confirmation, queue/driver registration blocks the
operation; idle temporary previews may be retired without changing durable
tasks. No source protocol, image enumeration, execution proof or limit changes.
Stored links/history/progress survive a recycled-file tombstone and can be reused
only for the same restored file identity. Uncertain operation/storage outcomes
are explicitly reported. Synthetic CI and user-operated real acceptance remain
different gates; production monitoring stays disabled.

## 2026-11-05 source reliability review

Scope: which pinned API host metadata requests start from, and how quickly they
stop. `crates/source-network` becomes the single definition of the existing pins;
no host is added or removed. Short-lived reader and download metadata clients may
start from the last pinned host that answered, in this process only. Connect
timeouts, a failover budget and a short outage cooldown in `workbench-sources`
bound account-module requests. The JM adapter's retry classification, pacing,
guards and physical `RequestTrace` accounting are unchanged, so existing request
budgets still count every attempt.

Media is deliberately unchanged: `IMAGE_DOMAIN` keeps its value and stays a single
exact host because media URLs are bound into plans, manifests and proofs. Serving
pages from another host would need its own decision and evidence. This review only
adds a host health record for that fetch, and `scripts/check-jm-hosts.ps1` reports
its reachability. No staging, promotion, replacement, deletion or completion path
changes. Health holds hostnames and closed error codes only, never routes, queries,
titles or account data. Tests are synthetic and perform no real source requests.

## 2026-11-05 moved root check review

Scope: a user-started check for completed ZIP records whose saved root has the same
id and path as the current library but an older file-system identity. By design
such records stay unavailable history, even when the folder is re-selected. The
user decided to add this check after 132 completed records showed as needing
attention while their files were intact.

A record moves to the current root only when the library read is complete, the ZIP
has the recorded size and SHA-256, the library indexed that same file at the same
relative path, its completed staging is absent, and its revision is unchanged at
commit. `root`, `output_identity`, `target_hash` and `revision` change together, so
the document's binding check still holds. Staging is checked first because the
command directory derives from the binding being replaced. `updated_at`, the archive
record, manifest hash and library entry do not change.

No download, staging execution, promotion, replacement, deletion, library write or
media write is added, and upstream behavior is not involved. A different path is
never adopted. Missing, changed or unverifiable outputs keep their records and are
only counted; absence does not become a new download. Compact history evidence has
no digest, so it cannot be proven and is left alone. Tests are synthetic.

## 2026-12-08 checkpoint persistence review

Scope: where a running download's staging checkpoint is persisted. The user asked for
the per-page cost of download bookkeeping to be removed after a synthetic measurement
showed it growing with completed history: each page wrote its write intent and its
completed record by rewriting all of `downloads.json`, which also holds every
completed task's checkpoint, report and file list. With 100 completed 300-page tasks
(12.5 MB ledger) one 300-page work spent about 41 s in those 600 rewrites (about
137 ms per page), independent of network speed.

The same `StagingCheckpoint`, in the same order and with the same durability (atomic
replace with sync before the call returns, so still before the page file is written),
now goes to `download-checkpoint-<task id>.json` in the private store. The file is bound
to the task id, approval revision and target hash; a file with any other binding is
never evidence. The ledger copy and its progress fields are refreshed from it on the
first checkpoint, at most about once a second afterwards (and never more than about a
tenth of the worker's time), on the final page, on a checkpoint recorded after pause,
and before any control, interruption or error write. Resume, the pause-time
completion check and abandoned-task cleanup read the bound file when present, else the
ledger copy; because the file is always written first, it is never older than the
ledger copy it supersedes. It is removed once the staging report is recorded, after
abandoned cleanup succeeds and when completed history is removed; a file left behind
only repeats the ledger.

Unchanged: authorization rechecks (each still rereads the ledger and library bytes),
task revision/approval/target bindings, request accounting, source protocol pins,
image concurrency, the staging layout and manifest/proof chain, completion,
materialization, promotion, replacement and deletion of media. No upstream behavior
is adopted, so no upstream re-review applies. Same measurement after the change:
about 11.5 ms per page and 5 ledger writes for the work; the rest is the retained
rereads. Tests are synthetic; no live source request or media download was run.

## 2026-12-08 ledger proof storage review

Scope: where each task's checkpoint, staging report and output file list are stored.
The user asked for structural stability and performance work. A synthetic completed
300-page task takes about 90 KB of `downloads.json`, almost all of it those three
fields, so about 250 completed works reach the ledger's 32 MB limit well before the
500-task limit; from then on every download write fails with `DOCUMENT_TOO_LARGE`.
Below that point each ledger write and each fresh read already grows with history
(200 completed works: about 150 ms per write, about 100 ms per fresh parse).

The fields keep their meaning and in-memory form. On disk, a row whose fields are not
empty now names `download-proof-<sha256>.json` in the private store, which holds those
fields and the task id (`downloads.json` value version 3). The ledger remains the only
commit point: the proof file is written with sync before the ledger that names it,
files are never changed in place, a file is hash checked and its task id compared when
loaded, and a missing or different file fails the whole read as `DOCUMENT_CORRUPT`
with no bytes changed, as a damaged ledger did before. Files are removed only under
the store lock and only when the committed ledger does not name them; a failed or
uncertain commit removes nothing. Version 2 documents read unchanged; later writes
move at most 32 inline proofs out per write. Older applications refuse version 3 with
`UNSUPPORTED_SCHEMA` instead of misreading it. A process keeps checked proofs by hash,
so an unchanged row neither rereads nor rewrites its file; ledger bytes are still
compared in full on every read.

Unchanged: every value the download service sees, all bindings, authorization
rechecks, checkpoints, staging, completion, materialization, promotion, replacement
and deletion of media. Same synthetic measurement after the change, 200 completed
works: 0.2 MB ledger, about 20 ms per write, about 7 ms for a fresh parse that loads
every proof file; 450 completed works fit (0.5 MB ledger). Tests are synthetic; no
live source request or media download was run.

## 2026-12-10 ASMR download review

Scope: real downloads of asmr.one work files into a separate ASMR folder. On
2026-12-10 the user approved the plan: tick files in a work's file tree (one version
pre-ticked, best quality first), stage, verify, then move into the ASMR folder, with
the queue shown beside comic downloads. Clicking "开始下载" authorizes exactly the
ticked files of that work, as a comic download click does. JM/Pica code, documents
and data are not touched.

Evidence: an anonymous read-only probe the same day (a few track lists, 1 KiB Range
reads at the start and end of one WAV and one MP3) found that media hosts answer
`206` directly without a token, honour start and tail ranges, and report a total
equal to the API's `size`; no content hash or ETag is offered. Stream addresses
carry a date, so they are never stored: every run and every refused or missing
address reads the track list again. The existing media host allowlist and
one-redirect rule apply unchanged. There is no upstream download implementation to
reuse, so no upstream review applies.

Rules for this scope:

- The ledger is its own document, `asmr-downloads.json`, so `downloads.json` and
  older applications are unaffected. It holds work id, file ids, safe relative paths,
  sizes, bytes received and the SHA-256 we compute; never URLs or tokens.
- The ASMR root is chosen once (default `ASMR下载` beside the comic library) and is
  bound by path and file-system identity; a changed identity stops work with
  `ASMR_ROOT_CHANGED`. Nothing is written outside it.
- Staging is `<root>/.asmr-staging/<task id>/`, one flat file per file id. A file is
  complete only when its length equals the size the site lists at that run; a size
  that changed since the task was created stops the task instead of mixing versions.
- Promotion moves each verified file to `<root>/<RJ code title>/<relative path>`
  with a no-replace rename. An existing file with the same size and SHA-256 counts as
  already present; any other existing file stops the task with
  `ASMR_TARGET_EXISTS` and keeps staging. Existing files are never overwritten.
- Partial staging is never removed automatically. Only the explicit cleanup of an
  abandoned task deletes that task's own staging files, by recorded name.
- Network, host and sign-in failures pause or fail the task; they never prove a file
  or work absent, and never mark a task complete.
- No replacement, deletion of library files, local-library or inventory change is
  added here; those stay separately gated.

Tests are synthetic; the live check is the user's own download after review.
