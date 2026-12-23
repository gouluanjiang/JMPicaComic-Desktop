# Current development handoff

## 1.5.0 Windows release preparation (2026-12-23)

Includes the ASMR downloads already on main (#77), reader page navigation,
library and queue improvements. See [release notes](RELEASE_NOTES_1.5.0.md).
Manual install only until the offline maintainer signs the exact installer
per [UPDATER_RELEASE.md](UPDATER_RELEASE.md). Keep the last signed release
as GitHub Latest until a matching signed manifest is available.

## 1.4.2 release preparation (2026-12-08)

Published 2026-12-08 (UTC 12:52), tag `v1.4.2` on `eb252a5`; built from the
main merge commit (artifact `16142155055`). The in-app update to 1.4.2 has not
been tried yet. Record:
[RELEASE_1.4.2_2026-12-08.md](RELEASE_1.4.2_2026-12-08.md).

1.4.2 ships performance and stability work on download
bookkeeping; UI and functions are unchanged. Gate reviews are the two
2026-12-08 sections of `DOWNLOAD_EXECUTOR_THAW_GATE.md`.

- Per-page checkpoints go to `download-checkpoint-<task id>.json`; the ledger
  copy is refreshed about once a second and on pause/finish/error/control
  (`7bbb3f1`). Synthetic, 100 completed 300-page tasks: 137 ms → 11.5 ms per
  page, 600 → 5 ledger writes per work.
- Each task's checkpoint, staging report and output file list live in
  content-addressed `download-proof-<sha256>.json`; `downloads.json` is value
  version 3 and keeps the hash (`b03b86f`, `daa35be`). Removes the ~250
  completed-work cliff at the 32 MB ledger limit. Synthetic, 200 completed
  works: 25 MB → 0.2 MB, write ~150 → ~20 ms, fresh parse ~100 → ~7 ms.
  Version 2 ledgers read unchanged and convert over the next writes (at most
  32 proofs per write); 1.4.1 and older refuse version 3 with
  `UNSUPPORTED_SCHEMA` and leave the bytes alone.
- Release builds use thin LTO (`03e7f88`); the CI release build step takes
  about 9–10 minutes instead of about 6.
- Measured but left alone at the user's choice: `library.json` (about 1 KB per
  work; 20,000 plain works ≈ 20 MB, rich metadata reaches 32 MB near 15,000)
  and the scan's per-batch full write plus full snapshot over IPC, which only
  matters for libraries of many thousands of works.
- Version 1.4.2 in `package.json`, `src-tauri/Cargo.toml`/`Cargo.lock`,
  `tauri.conf.json` (bundling `RELEASE_NOTES_1.4.2.md`) and the bug report
  template; docs index, project status and user guide name 1.4.2.

## 1.4.1 release preparation (2026-11-18)

Published 2026-11-19 (UTC 05:13), tag `v1.4.1` on `ffd7872`; the user's
in-app update from the #69 candidate to 1.4.1 succeeded. Record:
[RELEASE_1.4.1_2026-11-19.md](RELEASE_1.4.1_2026-11-19.md).

1.4.1 ships what main holds after 1.4.0: UI fixes (PR #65: select text
centred, JM weekly issue labels as "2026 年第 265 期 · 11.06–11.13", wider
reveal band for the reader window's title bar), stutter fixes (PR #66, #67,
#69) and the README screenshots retaken in 1.4.0 (PR #68). Functions and data
formats are unchanged.

- Stutter work, measured in the installed app over the WebView2 debug port:
  hidden pages skip renders unless their data changes (`dormant.ts`), stable
  context values (reader access, special follows, tag/author search, card
  download state), the download inventory keeps its object when unchanged and
  is no longer re-read on page switches, the recent-updates page asks
  `discovery_progress` first and skips the full catalog read and rebuild when
  the revisions match (`holds()`, same-revision skip), the followed-author list
  is memoized with `content-visibility`, date checks are cached, and
  `SourceWorkbench` is memoized with stable callbacks (`useLatestCallbacks`).
  Page switches now mostly show no frame over 50 ms; recent-updates repeat
  visits 56–66 ms; the first recent-updates visit after launch keeps one
  ~200 ms frame (one full catalog read).
- Kept on purpose: frontend DTO validation (field whitelist keeps URLs and
  credentials out of UI state; UNKNOWN normalisation), the download queue's
  file recheck on show and focus (tests pin it), mounted idle pages.
- The user ran builds of #67 and #69 on 2026-11-18 (read-only checks passed).
- Version 1.4.1 in `package.json`, `src-tauri/Cargo.toml`/`Cargo.lock`,
  `tauri.conf.json` (bundling `RELEASE_NOTES_1.4.1.md`) and the bug report
  template; docs index, project status and user guide name 1.4.1.

## Main window responsiveness (2026-11-17)

The user reported stalls after 1.4.0, worst with several small reader windows
open. Measured in the user's installed program over the WebView2 debug port
(read-only browsing; the port was closed afterwards):

- Scrolling and reader page turns were smooth. Every main-window state change
  froze it for 250-800 ms: page switches, details, sort, opening and closing
  readers, and each keystroke in the library search (up to 785 ms).
- CPU profiles: typing in the library search kept the window busy 2.1 s, 1.8 s
  of it in the hidden recent-updates page re-filtering its retained list, mostly
  `normalize("NFKC")` and three regex passes per tag in `content-filter.ts`.
  Opening a reader window sent `mangamonitor-history-changed`; the main window
  re-read history and re-rendered everything twice (~200 ms each).

Changes:
1. `content-filter.ts` classifies each tag string once (bounded cache, 50k).
2. `dormant.ts`: recent updates, ranking, author updates/search, special
   follows and viewing history skip main-window re-renders while hidden and
   catch up when shown. Only pages whose callbacks run from clicks; the source
   page, downloads and library are left as they were. The ASMR workspace is
   memoized (its props are plain values).
3. The library list follows the search text with `useDeferredValue`.
4. `useViewingHistory` moved from `App` into `ViewingHistoryPanel`, so a
   history change re-renders that page only.

Whether the slowdown grew with the retained recent-updates list rather than
with 1.4.0 itself was not compared against 1.3.0.

## 1.4.0 release preparation (2026-11-17)

The user chose to release before discussing ASMR downloads. 1.4.0 ships what
main holds after 1.3.0: the navy and gold theme with page help behind an (i)
button (PR #62, from the homepage session), the README rebuilt around
per-feature sections (PR #61), and no Windows title bar on the main and small
reader windows (PR #60). Functions and data formats are unchanged.

- The user live-tested the build of main's tree `7971704` (same as merge
  `1c8815b`) on 2026-11-17: new theme, window buttons, dragging, snapping,
  resizing, maximize, and the reader windows' title bar all fine.
- Version 1.4.0 in `package.json`, `src-tauri/Cargo.toml`/`Cargo.lock`,
  `tauri.conf.json` (bundling `RELEASE_NOTES_1.4.0.md`) and the bug report
  template; docs index, project status and user guide name 1.4.0.
- README screenshots retaken in the installed 1.4.0 on 2026-11-18 and attached
  to the v1.4.0 release. At the user's request every cover is one image they
  supplied, titles read 张飞1, 张飞2… and authors 刘备1, 刘备2…; work numbers
  are random. The replacement runs in the page before each shot and every shot
  was checked for leftover real titles, authors, covers and account names.

## Navy and gold theme, explanations behind (i) (2026-11-17)

The user compared a live mockup of the installed 1.3.0 program in two palettes
and chose dark navy with gold, the look of their azurlane-l2d-gallery. This
replaces the September purple accent of `MANGAMONITOR_UI_BASELINE_2026-09-09.md`;
layout, cover geometry and navigation order from that baseline are unchanged.

- One palette for the whole program. Purple accents became gold and purple or
  near-black surfaces became navy across every stylesheet (a mechanical recolour
  that keeps each colour's lightness and alpha); the tokens live at the top of
  `ui-theme.css` (`--accent`, `--on-accent`, `--surface`, `--raised`, `--text`,
  `--muted`). The ASMR section no longer has its own light theme or theme
  switch: it uses the same navy tokens, and the sidebar looks the same in both
  sections.
- One control shape and one badge style, in `ui-navy-gold.css` (loaded last):
  buttons, selects and search fields are pills; the primary action is solid
  gold; language, 新增 and ASMR badges share one rounded label.
- The user asked for no explanatory small text on the main screen of any page.
  Page subtitles, running statistics and help paragraphs are hidden until the
  page's (i) beside the title is opened (`PageHelp.tsx`). Alerts, status lines,
  empty states, copy feedback and paragraphs that hold a control stay visible.
- Tests: the ASMR theme test now checks the single theme; one colour expectation
  in the selection-dock test follows the new surface colour.

## Main window without the Windows title bar (2026-11-16)

User request after 1.3.0: hide the Windows title bar and put the window buttons in
the existing top bar.

- `tauri.conf.json` sets `decorations: false` for the main window, and
  `reader_windows.rs` for small reader windows (added after the user's candidate
  test: they asked for the reader windows too). `ReaderTitleBar` gives each reader
  window a bar that slides in when the pointer reaches the top 10 px: drag area,
  minimize, maximize and close; close runs the window's own close path, so the
  reading position is saved first. The reader capability gains the same window
  permissions except close. The main capability gains
  `core:window:allow-start-dragging`, `allow-internal-toggle-maximize`,
  `allow-minimize`, `allow-toggle-maximize`, `allow-close`, `allow-is-maximized`
  and `allow-is-fullscreen`.
- `WindowControls.tsx` draws minimize, maximize/restore and close fixed in the
  top-right corner over the comic or ASMR top bar (white on the ASMR bar, with a
  dark ground over the in-app reader, hidden in fullscreen). Close sends the same
  close request as the system button, so reader-window handling is unchanged. The
  window is asked whether it is maximized or fullscreen at start and after each
  resize (screen sizes cannot tell them apart with an auto-hidden taskbar); test
  bridges lack window metadata, so there the buttons stay in the normal state.
- The comic top bar and the ASMR top bar (and their title text) carry
  `data-tauri-drag-region`: dragging moves the window, double-click maximizes.
  Both bars keep clear of the buttons.
- Not verifiable in CI: snapping, edge resizing and the Windows 11 snap layout
  menu on a real undecorated window; the user checks these on the candidate.

## 1.3.0 release preparation (2026-11-14)

The user chose to release before starting ASMR downloads. 1.3.0 ships what main
holds after PR #57: the resizable small video with picture-in-picture (PR #55)
and the asmr.one account (PR #56 sign-in and lists, PR #57 marks, ratings,
playlists and auto-marking), all live-tested by the user. Comic behaviour and
document formats are unchanged.

- Version 1.3.0 in `package.json`, `src-tauri/Cargo.toml`/`Cargo.lock`,
  `tauri.conf.json` (which now bundles `RELEASE_NOTES_1.3.0.md`) and the bug
  report template. README, project status, docs index and user guide name 1.3.0.
- This is the first in-app update between two public versions (1.2.0 → 1.3.0).
  Release steps follow `UPDATER_RELEASE.md` and the 1.2.0 record.
- Next after the release: ASMR downloads and local library, which need
  `DOWNLOAD_EXECUTOR_THAW_GATE.md` first.

## ASMR account, step 2: marks, ratings, playlists, auto-marking (2026-11-14)

Opened by the user after step 1 was live-tested (sign-in, session kept across
restart, favourites, playlists, marks, sign-out all fine) and PR #56 merged.

- Write endpoints were read from the site's own JavaScript bundles in the user's
  signed-in browser; nothing was clicked and no write request was sent:
  `PUT review {work_id, rating?, progress?}` (the site sends only the changed
  field), `DELETE review?work_id=`, `POST playlist/add-works-to-playlist` and
  `remove-works-from-playlist {id, works:[ids]}`, `POST playlist/create-playlist
  {name, privacy, locale, description, works}`, `POST playlist/edit-playlist-metadata
  {id, data:{name, privacy, description}}`, `POST playlist/delete-playlist {id}`.
  Privacy is 0 private, 1 unlisted, 2 public. `__SYS_PLAYLIST_MARKED` / `_LIKED`
  are the site's reserved lists, shown as 我标记的 / 我喜欢的 (now confirmed).
- `asmr-source`: `set_review`, `delete_review`, `work_playlists`,
  `playlist_change`, `playlist_create`, `playlist_edit`, `playlist_delete`. All are
  refused locally while signed out and validate before any request; reserved list
  names cannot be created. New commands `asmr_review_set`, `asmr_review_delete`,
  `asmr_work_playlists`, `asmr_playlist_change`, `asmr_playlist_create`,
  `asmr_playlist_edit`, `asmr_playlist_delete`, main window only.
- UI: the details panel has mark buttons, 1–5 stars and 清除 (removes both), plus
  a playlist picker with a checkbox per list. The playlists page creates, edits and
  deletes the listener's own lists; deletion asks first. A change updates cards
  already listed.
- Auto-marking (`asmr-marks.ts`, on by default, switch in the account menu): when a
  work starts, none/想听 → 在听; when the last file of the queue ends, none/想听/在听
  → 听过. Only works whose mark was read signed in from the details panel are
  touched; 听过, 重听 and 搁置 are never changed.
- Live-tested by the user on candidate `baa5d5b` (2026-11-14) against the real
  account: changing marks, rating and clearing, adding to and removing from a
  playlist, creating, editing and deleting a scratch playlist, and auto-marking
  (unmarked → 在听, 重听/搁置 untouched) all matched the site.

## ASMR account, step 1: sign-in and read-only lists (2026-11-13)

The user dropped the planned follows feature: the asmr.one account already has
marks and playlists, and that is enough. The account is connected instead. Scope
agreed with the user: keep the session as long as possible, auto-marking on,
playlists as on the site, "收藏" means works carrying a mark. This step reads only.

- Seen read-only in the user's signed-in browser (shapes only, no values kept):
  the token is a JWT valid for 365 days; `GET auth/me`; `GET review?order=
  updated_at&sort=&page=[&filter=<mark>]` with `progress`, `userRating`,
  `updated_at` per work and pages of 20; `GET playlist/get-playlists`,
  `get-playlist-works` (pagination key `page`) and
  `get-work-exist-status-in-my-playlists`; `GET work/<id>` carries the mark and
  rating while `workInfo/<id>` does not; list works carry `userRating` only.
  The sign-in request (`POST auth/me` with name and password) and every write
  endpoint are unverified.
- `asmr-source` sends the token as a bearer header to the pinned API hosts only,
  never to media hosts, and not with the sign-in request. A 401 while signed in is
  `ASMR_LOGIN_EXPIRED`; the desktop then forgets the session.
- The session (`{"version":1,"name","token"}`) lives in its own fixed Windows
  credential slot, `WindowsAsmrSession`, separate from the comic source slots. No
  password is stored. The renderer learns only the account name.
- Commands `asmr_account`, `asmr_login`, `asmr_logout`, `asmr_reviews`,
  `asmr_playlists`, `asmr_playlist_works`, main window only.
- UI: an account button in the ASMR top bar with a sign-in dialog, sidebar entries
  "我的收藏" and "播放列表", mark badges on cards and the mark and rating in details.
- Next (step 2, writes to the real account, to be opened separately): change
  marks and ratings, add to and remove from playlists, create/rename/delete
  playlists, and auto-marking that never overwrites 重听 or 搁置.
- Rust was not compiled locally. The browser specs were not run locally either:
  the installed Playwright browser is older than the project's and was not
  downloaded.

## ASMR small video: resize and picture-in-picture (2026-11-12)

First roadmap item after 1.2.0, frontend only (`AsmrPlayer.tsx`, `asmr.css`).

- The small video takes the playing video's own aspect ratio (16:9 until metadata
  arrives, limited to 0.4–3) and resizes from its four corners; the opposite corner
  stays put. Width is at least 200 px, bounded by the section and the bar, and
  stored in local storage (`jmpicacomic.asmr.videoWidth`). The overlaid subtitle
  scales with the box through a container query.
- A "画中画" button on the small video and in the full player calls
  `requestPictureInPicture()` on the same element. It is rendered only when
  `document.pictureInPictureEnabled` is true. Releasing a drag outside the program
  window also asks for it. While it is active the small box is hidden; stopping the
  player or switching to audio leaves it.
- The user tested the candidate built from `fc17e4f` on 2026-11-12: resizing, the
  button and releasing a drag outside the window all work in WebView2. Merged as
  PR #55; not released yet.

## 1.2.0 release preparation and roadmap (2026-11-11)

PR #51 (ASMR player, desktop subtitles) merged after the user's live test of the
candidate built from `41bcfda`. PR #52 fixed two scroll races in
`recent-ui.spec.ts`; it changes tests only. Main was `03bd359` with all checks green.

The user approved a release before the remaining ASMR steps and left the order to
the maintainer session. 1.2.0 ships what main already holds: the in-app updater
(#47) and the ASMR section's browsing (#49, #50) and online player (#51). Comic
behaviour and document formats are unchanged.

- The version is 1.2.0 in `package.json`, `Cargo.toml`, `Cargo.lock`,
  `tauri.conf.json` (also the bundled release-notes path) and the issue template.
  Notes are in `RELEASE_NOTES_1.2.0.md`. The README now describes the updater and the
  ASMR section and no longer lists video sources.
- This is the first release that needs [UPDATER_RELEASE.md](UPDATER_RELEASE.md):
  sign the verified installer, write `latest.json`, add it to `SHA256SUMS.txt`.
  Publishing still needs the user's explicit confirmation.
- 1.2.0 was published on 2026-11-12 at the user's explicit confirmation: tag
  `v1.2.0` on main merge `38ef278`. The record is
  [RELEASE_1.2.0_2026-11-12.md](RELEASE_1.2.0_2026-11-12.md).
- The candidate installed on the user's machine reported 1.1.0 and contained the
  updater, so it ran the first real in-app update, to 1.2.0. The user confirmed it;
  the installed hash and the registered version match. An update between two
  public versions has not happened yet.
- A read-only sample of the 50 newest works' file lists (2026-11-11) found only VTT
  and LRC subtitles, only WAV, MP3 and MP4 media, and the site's low-quality stream
  only on WAV files. ASS support therefore waits until after account sync, and the
  low-quality fallback is not worth building.
- `production_enabled=false` is unchanged.

Roadmap after 1.2.0, agreed with the user on 2026-11-11. This is planning only:
nothing below is built, and it grants no authority for account actions or downloads.

1. **Small video.** The user reads comics while watching, so the picture has to be
   able to leave the app window.
   - The in-page small video (320 px wide and 16:9 today) becomes resizable by its
     edges or corners and keeps the video's own aspect ratio. The size is
     remembered, has a minimum of about 200 px, never exceeds the section area above
     the bar, and the overlaid subtitle scales with it.
   - A pop-out uses ordinary video picture-in-picture: a button, plus an attempt to
     pop out when the box is dragged to the window edge. Burned-in subtitles show
     anyway. For separate subtitle files the user accepts the desktop subtitle
     window. WebView2 support is unverified, so probe first; the fallbacks are
     Document Picture-in-Picture or an own native video window.
   - There will be no separate pop-out player window.
   - Suggested: ship this batch as its own small release.
2. **Follows.** Circles, voice actors, tags and single works, each checked at
   startup or manually. New works appear on a "关注更新" page in the ASMR sidebar
   with an unread count and no Windows notifications. A tag follow reports only
   works added after the follow, and a check reads only the newest page.
3. **Account sync.** Favourites, playlists and listening marks. The site's login and
   marking API has not been probed. Writes are real account actions.
4. **Downloads and the local library.** These need `DOWNLOAD_EXECUTOR_THAW_GATE.md`.

Deferred after the sample above: ASS subtitles (timing and plain text only), until
a real work needs them. Transcoding and a bundled ffmpeg are ruled out.

Still open from 1.1.0: the interactive installer pages are untested, LOCAL-03 was
not re-checked, and one failure of `author-workspace-ui.spec.ts:7` is unexplained.

## ASMR section, step 2: online player (2026-11-07)

The user asked for the player next, with a video player for works that ship subtitled
videos. Media streams online only; nothing is written to disk.

- `asmr-source` now keeps each file's stream address native (`AsmrMedia`) and gives the
  renderer only a `fileId` per file. Addresses must be HTTPS on `*.kiko-play-niptan.one`
  or a pinned API host, on the default port and without credentials; one redirect is
  followed only to another allowed address. Files with `.mp4/.m4v/.webm/.mkv/.mov`
  are typed `video`.
- Audio and video play through the `asmrmedia` URI scheme
  (`http://asmrmedia.localhost/<work>-<file>` on Windows), served to the main window
  only. Each request fetches one byte range of at most 2 MiB upstream and answers
  206, so memory stays bounded. Addresses are cached per work for an hour (32 works);
  a 403/404 refreshes them once. The CSP adds `media-src` for this scheme only.
- `asmr_subtitle` returns VTT/LRC/SRT text (max 2 MiB; UTF-8 or UTF-16 with BOM).
- The UI (`asmr-media.ts`, `asmr-player.ts`, `AsmrPlayer.tsx`): a bottom bar, a full
  player with a subtitle list and queue, a small floating video, element fullscreen,
  keyboard keys (Space/K, ←/→ 10 s, Shift for 30 s, M, Shift+N/P, Esc, ↑/↓ in the full
  player), Windows media keys via Media Session, a sleep timer with fade-out, playback
  speed, and per-file positions plus last-played file in local storage (300 each).
  Playback continues while the comic section is shown.
- After the first live test the user asked for subtitles while the player is collapsed,
  movable anywhere on the desktop like music-player lyrics, and a draggable video box.
  `asmr_lyrics.rs` opens `asmr-lyrics`: undecorated, transparent, always on top, not in
  the taskbar, not focused on open. Its capability (`asmr-lyrics.json`) allows only
  `asmr_lyrics_current`, `asmr_lyrics_close`, event listening and
  `core:window:allow-start-dragging`. The main window sends each line with
  `asmr_lyrics_line` (control characters dropped, 1000 characters max). Moves and
  resizes are reported back to the main window and stored in local storage. A saved
  placement is reused only if at least 40 px of it is on a current screen. The window
  shows while a subtitled file plays, hides for files without subtitles and closes
  with the player. It is on by default, and its own close button turns it off. The
  small video box can be dragged inside the section and its position is remembered.
- Version folders: Chinese, subtitled, lossless and non-bonus folders score higher.
  A tie that only sound effects separate asks once; the choice is remembered.
- Not in this step: the pop-out player window, ASS subtitles, and formats WebView2
  cannot decode (the player reports these instead of transcoding).
- Local Rust builds failed with LNK1104 on this machine (even with an ASCII target
  directory), so the Rust changes were compiled and tested only in CI.

## ASMR section, step 1: browsing (2026-11-07)

The user chose to add ASMR from asmr.one; video sources are dropped. Requirements were
agreed in Q&A: a separate light, site-like section; follows for circles, voice actors,
tags and work updates; online playback first; two-way account sync; downloads later.
This step adds read-only browsing only.

- `crates/asmr-source` is a separate client, so JM/Pica code and data are unchanged. It
  covers works (sort/subtitle filter), popular (POST), search, circle/voice-actor/tag
  works, index lists, work info plus file tree, and covers. It uses pinned API hosts
  `api.asmr-200.com`, `api.asmr-300.com` and `api.asmr.one`, moving to the next host
  only on network or 5xx failures. It sends no cookies and follows no redirects.
  Responses are normalized and bounded, and media URLs are dropped. Covers come from
  the API host and return as sniffed `data:` URLs.
- Desktop commands `asmr_*` are granted to the main window only (`workbench-asmr`).
  Index lists are cached for 30 minutes.
- The UI (`src/asmr/`) is a fixed overlay to the right of the sidebar. Comic pages stay
  mounted underneath, inert, so their state and scroll positions survive. The
  "漫画 / ASMR" choice persists in local storage.
- Next steps: the online player (bottom bar, full player, pop-out window, subtitles,
  position memory, sleep timer), then follows with startup/manual checks, then account
  sync. Downloads come later and need `DOWNLOAD_EXECUTOR_THAW_GATE.md`.

## In-app updater (2026-11-06)

The user asked for an updater that checks at launch and installs on confirmation.
`apps/local-workbench/src-tauri/src/updater.rs` wraps `tauri-plugin-updater` 2.12.0
in two main-window commands. The plugin's own commands are not granted. Installing
requires a version from a check in this run, a verified minisign signature whose
signed file name carries that version, and an idle download queue (the recycle
guard). CI never contacts GitHub (`UPDATE_DISABLED_IN_CI`). The startup preference
lives in WebView local storage, so the preferences document format is unchanged.
Release steps, key location and key-loss consequences are in
[UPDATER_RELEASE.md](UPDATER_RELEASE.md). This is not a media download and does not
touch `DOWNLOAD_EXECUTOR_THAW_GATE.md` scopes. A real update can only be tested once
a release with the updater is installed and a later release publishes `latest.json`.
The user also named the future sources: ASMR from asmr.one and video from
hanime1.me. Neither has been evaluated or started.

## 1.1.0 release preparation (2026-11-05)

The repository is now `gouluanjiang/JMPicaComic-Desktop` (old URLs redirect). The
app display name changes in 1.1.0; the install name `MangaMonitor Dev`, identifier
`com.mangamonitor.workbench.preview`, executable name, data directory and credential
namespace do not, so existing data keeps working. Cover-first UI, JM host refresh and
verification, weekly type fallback, added-date correction, the moved root check
(see `DOWNLOAD_EXECUTOR_THAW_GATE.md`), batch history removal, larger text and the
bounded list-position restore (PR #33, below) shipped in this cycle.
Cached Tauri build output holds absolute paths, so renaming the repository requires
clearing `desktop-windows-*` Actions caches. Future wishes in the README (updater,
ASMR and video) are not started and grant no authority. `production_enabled=false`
is unchanged.

## Discovery author-position restore follow-up (2026-10-07)

The user requested an independent **draft** repair for the post-merge UI failure
on main `5f74c6731c0fcb7d80fd507710952202e40832ea`, tracked in
[PR #33](https://github.com/gouluanjiang/MangaMonitor-AI/pull/33).
The user approved it for 1.1.0 on 2026-11-05, after a bound was added to its restore wait. Its body records the exact
reproduction and repair revisions, CI runs and geometry evidence.

[UI run 37621645636](https://github.com/gouluanjiang/MangaMonitor-AI/actions/runs/37621645636)
retained the selected author and works, but returning from the library first
rendered a 4228 px estimated grid, then a 5463.75 px measured grid. The browser
clamped the saved 6077 scroll position to 4841 during the smaller layout and the
application did not restore it after the final height arrived. This is a product
restore lifecycle defect; a successful unchanged-source retry is not a repair.

The test-only revision `ffe7db456d37de4d4b1317b7e4390499f04a2c97`
[reproduced a 124 px position loss](https://github.com/gouluanjiang/MangaMonitor-AI/actions/runs/37626861950)
after deliberately delayed row measurement, failing the unchanged 2 px position
limit while the other 273 browser cases passed.

The follow-up keeps the original anchor until real rows are measured, their
extent is committed and the browser reaches the corresponding scroll target.
The browsing cache waits for that restore to finish. Real user input still
cancels the old restore. Controlled synthetic regressions hold row measurement
across remount, retain the original strict assertions and check a second page
round trip. Formal verification stays in CI; current-head results belong to
PR #33. No source requests, release, installation, dependency or CI migration
changes are part of this repair. Production monitoring stays disabled.

## Whole-project stability maintenance (2026-10-07)

The user requested a full-project stability review after the review and merge of
[PR #30](https://github.com/gouluanjiang/MangaMonitor-AI/pull/30).
The reviewed main baseline is `012146b1a78c76013019276fe29b7f6d42099ab7`.
Before submission, CI-only PR #31 independently merged as
`f90bdae7a7c9d6cee9a4553775780346d796f860`; this repair is based on that latest main,
with no application-source difference introduced by #31.
See [the stability review](archive/desktop-development/STABILITY_REVIEW_2026-10-07.md) for concrete findings,
targeted repairs, dependency advisory provenance, measured cache retention,
required CI evidence and long-term capacity/acceptance boundaries.
The repair and current-head CI evidence are tracked in
[PR #32](https://github.com/gouluanjiang/MangaMonitor-AI/pull/32).

This batch addresses JM preflight cancellation, completed staging cleanup and
history proof retention, bounded browsing/session caches, page-origin anchoring,
and minimal Tauri/rustls/source-map-js security patches. The repeated LOCAL-03
cold-reload failure retains its strict zero-scroll assertion and gains a
deterministic geometry regression; an unchanged-source retry is not a repair.
Formal acceptance belongs to this maintenance PR's current-head CI.
No public release or installed application is replaced. Node Action/Ubuntu
migration was handled separately by PR #31; production monitoring stays disabled.
Historical waived cases and the installation/native UI limits below remain.

## 1.0.2 formal delivery completed (2026-10-03)

[v1.0.2 is public](https://github.com/gouluanjiang/MangaMonitor-AI/releases/tag/v1.0.2).
PR #28 merged the cumulative work; GitHub also marks #23–#27 merged through
ancestry. The reviewed source is `2a6aa1faef5b4353b555a97cfc19a0b8847c087f`,
the build checkout is `d991753ca1e52b4a76d450167ff88375ce5e8d5d`, and the actual
merge / release tag is `457e6fef9ceebaa220ebcb0223da30de7be00c9c`.
All three share tree `76732cebfefe1e03b5eb9f4093fd86f249975217`.
Release-source CI and the automatically triggered main CI all passed.
The public ZIP, installer, manifest and checksums were downloaded back and
verified. Do not rebuild, replace those assets or move the tag for these
documentation-only updates. See [the release record](RELEASE_1.0.2_2026-10-03.md).

After user authorization and a fresh backup, the existing current-user desktop
installation was upgraded and its seven payloads checked against the manifest.
Local NSIS attempts did not replace the target; delivery used atomic replacement
from the verified release payloads, retaining the compatible existing uninstaller.
The original desktop shortcut launched the exact final executable. The app ID,
credential namespace and data directory remain unchanged. Profile documents were
byte-identical across installation; startup effects and native-UI limitations
are recorded separately, without treating process launch as UI acceptance.
Original development checkouts were not switched or overwritten.

The local matrix remains 28 PASS, 0 FAIL, 0 BLOCKED, 8 WAIVED, 1 UNTESTED.
R05/D02/P01/P02/P03/P04/B03/B05 were explicitly waived; do not restart them.
B06 remains the user's natural future-update experience. LOCAL-03 is unresolved,
not repaired by an unchanged-SHA successful retry. Generated test media and their
identified records are absent from the real library. No real manga was downloaded
or deleted for release validation, and cloud monitoring remains disabled.

Later work is maintenance requested by the user, not a revival of old roadmaps.
The dated sections below retain their original evidence and authority boundaries;
their historical “unmerged / uninstalled” states do not describe current delivery.

## Windows local follow-up — recycle rejection repair (2026-10-03)

The authorized local follow-up fixes stale recent-card metadata after opening
details and adds test-only Windows fault probes. See
[the follow-up contract](archive/desktop-development/WINDOWS_LOCAL_VALIDATION_FOLLOWUP_2026-10-02.md).
It is isolated on `codex/windows-metadata-validation-20261002`, based on the
cloud handoff below. The metadata fix passed CI and targeted exact-frontend
retests at `161348698ce746ce719420b65a635676d4eb6175`; that exact Windows
candidate was also used for the authorized native checks. The cumulative local
matrix is 28 passed, 8 not fully covered, and 1 natural-update notification case
still requiring user experience. Evidence remains revision- and layer-qualified;
this is not 37 native passes on one candidate.

Native validation found LOCAL-02: a reader-busy recycle rejection incorrectly
invalidated every displayed library status. The user authorized a narrow repair.
Pre-operation busy/unsupported refusals now report through the existing file-action
message and retain inventory readiness. Unknown failures and uncertain recycle
outcomes remain conservative; actual inventory errors also make the counts and
filters agree with the pending-verification cards. Synthetic controller/browser
regressions were added. Candidate
`068b66b9ee0a9684472318af10bb60b08384e443` passed baseline, frontend (362 logic /
269 browser, frontend attempt 2) and Windows desktop CI. Its manifest, all eight
payload hashes and runtime source revision were verified before the targeted
native retest. On 2026-10-03 the generated ZIP passed two occupied-file refusals,
available-filter and detail consistency, reader-close recovery, and cancellation
of the native recycle confirmation. File hashes and protected library records
remained intact. No deletion was confirmed in this retest. See the follow-up
contract for candidate hashes, run links and remaining limitations.

The first frontend attempt also recorded LOCAL-03: an existing recent-feed test
observed scrollTop 15 instead of 0 after cold reload. The unchanged-SHA retry
passed, without relaxing the assertion. Its trace is retained; the root cause
is unresolved and must not be reported as repaired. The cumulative 28/8/1 matrix
still retains each case's actual revision and test layer.

No merge, release or shortcut replacement has occurred. The original local
development checkout is unchanged. No further test-isolation application code
or test-only production bypass is authorized by this repair.

## Cloud long regression and measured fixes — candidate for local acceptance (2026-10-02)

Use [the complete long-regression report](archive/desktop-development/LONG_REGRESSION_2026-10-02.md) and
[draft PR #26](https://github.com/gouluanjiang/MangaMonitor-AI/pull/26) for this
batch. Its baseline is `9afbb4b0470b3939b9f8f8e0848dcc1c3a8b3827`, which contains
PR #24/#25 and differs from application/test `19b50a4` only in delivery docs.
Remote `main` remains older. Work is isolated on `codex/long-regression-20261002`;
PRs #24, #25 and #26 are drafts and unmerged.

The exact application candidate is
`1cba4b81eaf439de9d00c47a42aeb11027b1e1fa` (`1.0.2-rc.3`). Baseline, frontend
(356 logic / 268 browser), and Windows desktop CI all passed on that SHA. The
[Windows candidate](https://github.com/gouluanjiang/MangaMonitor-AI/actions/runs/36986184306/artifacts/11218078107)
contains installer `MangaMonitor Dev_1.0.2-rc.3_x64-setup.exe`, SHA-256
`08c1ebf132672781719618f097bcd1c68deee9c3d5b123eedc7e211f531a3437`.
The report gives all executable/archive hashes and source/config/manifest proof.
Later documentation/evidence commits do not replace this candidate.

The original same-process four-hour UI and parallel native-storage baselines
completed before application edits. Three measured fixes release closed author
tab positions, avoid unrelated large-list filter/sort work, and reuse the
existing exact-byte cache for one observation document. Expected behavior:
open/hidden tabs retain position; source order and explicit-label filtering stay
the same; fresh data and CAS/atomic-write protection remain; closed tabs no
longer retain work-key arrays. The observation cache reduces the measured large
detail commit from 99.17 to 66.38 ms with a measured peak-RSS cost of about 66 MiB
in the diagnostic. Whole-program memory growth is not declared fully resolved.

All media/files/accounts are generated mocks or isolated CI fixtures. No real
library, real credentials, source pressure, real manga download/delete, security
change, merge, release or user installation occurred. Windows CI tested native
WebView/restart, generated-file recycle and isolated silent installation, but
the candidate is **not installed locally**. Physical reader close/media use,
Explorer selection, interactive/historical upgrade, multi-hour Windows resource
behavior and real future special-follow notifications remain local acceptance
items. Per-launch fixed new badges, special unread and manual scan markers keep
their separate meanings; synthetic success does not grant user acceptance.


## Library and browsing follow-ups — delivered for acceptance (2026-10-01)

Application/test revision `19b50a4` on `codex/library-browse-followups` passed
baseline, 355 logic / 268 browser cases, Windows native IPC/Clippy and isolated
installer/WebView/restart/data-preservation checks. Draft PR #25 is stacked on
#24 and remains unmerged. See [this batch contract](archive/desktop-development/LIBRARY_BROWSING_FOLLOWUPS_2026-10-01.md)
for run links, exact candidate hash, compatibility and acceptance steps.

The user resumed after a Codex restart and added naturally wrapping author tabs.
The delivered batch includes history covers, five-action local menus with
confirmed recoverable recycling, detail special follow, combined recent feeds,
and independent previous-browsing new badges. No overall UI redesign, full
author scan or real manga download/deletion was used in verification.

After fresh permission to close the current windows, the hash-verified candidate
updated the existing Dev desktop entry. Bounded native checks confirmed startup,
history covers, five-action menu/cancel, combined source browsing/position and
first-use baselines. Existing protected records remained byte-identical. The
main window is open. User acceptance, real special-follow future updates, and
natural browse-new changes remain pending; do not mark these accepted based on
synthetic CI. No merge or public release was performed. Existing document formats
remain; optional per-account/source/surface sidecars are independent of special
unread and successful scan markers.

## Download tag whitespace compatibility (2026-10-01)

After the diagnostic-only candidate a0e868a was installed on the user's
explicit request, the user approved a generic fix for tag-control rejection.
New download preparation normalizes whitespace controls in tags to word
separators, checks the original character bounds before trimming, and keeps
non-whitespace controls rejected. Strict stored-document validation, existing
record bytes and task bindings remain unchanged; no schema migration is needed.
Both single and batch preparation use the same service boundary. Tests use
synthetic metadata and isolated ledgers only, without source requests or media
execution. Source `0fdc8fc` passed its CI and exact-candidate installation; the
user explicitly accepted the correction. That acceptance is separate from the
new library/browsing batch.
The details are in [the metadata contract](archive/desktop-development/DOWNLOAD_METADATA_DIAGNOSTICS_2026-10-01.md).
Keep draft PR #24 unmerged and do not perform a real manga download for verification.

## Synthetic download metadata diagnostics (2026-10-01)

The user approved generic validation, error classification and diagnostic work
with synthetic data only. See [the scoped change](archive/desktop-development/DOWNLOAD_METADATA_DIAGNOSTICS_2026-10-01.md).
The implementation preserves the existing admission rules and all persisted
formats, adds redacted field-specific preparation errors, and retains at most
20 preparation diagnostics for the current process. It does not normalize
rejected metadata, request real source data or recover a particular work.
The exact checked revision and current CI evidence for this follow-up are
tracked in [draft PR #24](https://github.com/gouluanjiang/MangaMonitor-AI/pull/24).
Browser discovery explicitly includes the diagnostic-panel regressions. Keep
the draft unmerged; synthetic verification does not establish live acceptance
or authorize installing against the real profile.

## Active author workspace batch (2026-10-01)

The user approved six improvements in five sequential stages; see
[the implementation contract](archive/desktop-development/AUTHOR_WORKSPACE_2026-10-01.md). Work is on
`codex/author-workspace-improvements`, based on the already CI-verified PR #23
head `2f39585`. Do not replace the outstanding recent-list repair or merge/release
this batch. Cross-source identical full author names reuse a runtime search tab
by explicit user choice; this is not author identity or ownership consolidation.

All five implementation stages are now present as separate commits: retained
author tabs/progressive search/timing, special baselines and unread updates,
bounded cover retries, deliberate viewing history, and successful manual scan
markers. See the batch contract's engineering checkpoint for exact CI evidence.
Early native stages passed Windows CI. The controlled, already-built-artifact
comparison measured median first visible results of 3,057.5 → 185.2 ms and
complete visible results of 3,057.5 → 1,481.7 ms with the same four synthetic
source requests; this is not a real-website measurement. Combined revision
`e49c1ed` passed baseline, 323 logic / 251 browser cases and Windows checks,
including the corrected clipped-row anchor boundary. Exact-candidate native
checks preserved sessions, library state, independent tabs, history semantics,
and recent-feed positions; protected data hashes remained unchanged.

Native timings exposed repeated large-catalog parsing as the remaining search
bottleneck. The follow-up shares a verified immutable checkpoint parse per root,
still checking disk bytes and revisions on every reuse, and avoids whole-pool
replay before returning an author's known observations. It also measures actual
card viewport intersection, including virtual row replacement. No stored format
or author-attribution rule changes. Final application revision `4b18417` passed
baseline `36839431821`, UI `36839431796` (323 logic / 251 browser cases), and
Windows `36839431921`. Its hash-verified candidate passed bounded native cold
startup/history/session/position checks. The same real-profile author query
improved from 13,897 to 6,182 ms for first records and from 58,023 to 20,572 ms
for completion, retaining result and ownership counts; live network conditions
were not controlled. Protected records stayed byte-identical. Formal install
and shortcuts remain unchanged. Draft PR #24 is unmerged; user acceptance and
public release are separate. Future special updates, natural cover outages and
later manual scan markers have synthetic evidence and still need real usage.

Updated 2026-10-02. This is the continuation entry point. Read [project status](PROJECT_STATUS.md) for current product scope and [the documentation index](README.md) for supporting contracts. Historical plans do not restore cancelled features or grant execution authority.

## Current maintenance batch

The user authorized the [independently reviewed maintenance fixes](archive/desktop-development/MAINTENANCE_AUDIT_2026-09-30.md) and subsequently rejected the latency/failures of proactive recent-feed label verification. The accepted replacement uses existing explicit tags only: unknown works display and remain operable immediately, no filtering detail requests or verification placeholders, natural metadata updates filter lists without interrupting an open reader. JM female-category filtering remains. Version `1.0.2-rc.2` carries this correction; it is a candidate, not a release declaration.

Library, download and author-catalog format changes were explicitly approved: old data migrates in memory only on read; ordinary CAS/atomic writes use version 2; old programs reject unsupported formats. The user later removed the source/isolated-validation-only restriction and authorized overnight fixes, native verification and routine useful optimizations. Do not launch an older app against newly saved data. Live inspection confirmed an outdated shortcut caused `UNSUPPORTED_SCHEMA`; a compatible candidate reads the existing catalog correctly. Preserve backed-up records and verify the final shortcut target and cold restart. Application revision `d50e91204f4c38827d8427600aec5950633aaff8` passed its engineering checks, but its strict label-gating experience was rejected. New rc.2 changes require fresh CI and native evidence. No public release, manga deletion or unrequested download is part of the overnight work.

Overnight scope and validation are tracked in [the performance follow-up](archive/desktop-development/NIGHT_MAINTENANCE_2026-10-01.md). The follow-up `1.0.2-rc.3` adds per-root in-process storage queuing and releases account guards during local context reads after rc.2 native browsing exposed intermittent supplement/history warnings. Source `d12056c` passed UI CI (308 logic and 242 browser tests), baseline and desktop CI. Native JM/Pica/catalog checks, manifest verification, protected-record comparison and actual desktop-shortcut cold startup passed; both Dev launchers select the compatible candidate. The overnight heartbeat is paused. This is agent verification, not user acceptance or public release.

The user then reported recent-feed flicker and authorized Computer Use diagnosis and repair. Native observation reproduced cards alternating between two positions with no scroll input. The uniform virtual grid repeatedly resampled the first mounted row as its global stride; unequal row heights could change which row was measured and cause a feedback loop. The current correction observes all mounted rows, keeps a stable maximum stride for the current width and preserves the visible anchor when measurements grow. A real resize may shrink/recompute the stride. New deep-history stability/growth/resize regressions and the shared-grid suites require CI and native verification. Do not start a full source scan for this layout fix. The user explicitly requested no further quota checks during this follow-up.

Flicker correction `b3262f1` passed baseline/desktop/UI CI (308 logic and 244 browser tests), candidate integrity, protected-record comparison, bounded native JM/Pica browsing and shortcut cold-start checks. User acceptance remains separate. A subsequent read-only investigation reproduced another issue: merging later live pages ahead of retained history moved a saved work to an earlier location without any filtering change. The user authorized its repair on 2026-10-01, keeping AI filtering unchanged. The reader now owns the displayed order separately from pagination and metadata. Automatic pages/history enrich records in place and append new identities; a successful explicit refresh may rebuild the known source order. Failures preserve the previous list, and late history must not cause a second reorder. The affected synthetic regressions and candidate delivery require fresh verification; do not repeat the full author campaign or claim the user's unrecorded disappearance was conclusively caused by this reproduced movement.

The earlier author coverage campaign has completed its private checks: all 28 known works, both sources for the 826 followed authors, continuous recent-feed supplementation and residual evidence review. This records that bounded campaign, not a guarantee about every work on either website. It does not require another full scan for unrelated maintenance.

## Delivered version

The agreed local V1 is complete and [1.0.1 is formally released](https://github.com/gouluanjiang/MangaMonitor-AI/releases/tag/v1.0.1). User experience acceptance, project-review corrections, release preparation, agent-operated all-followed-author acceptance, the bounded JM pagination correction, publication and local upgrade are complete. User acceptance and agent verification remain separate evidence.

- Reviewed application source: `6446e1ebdaac7f3275ef8492cbe3c36aa2fedb04`.
- PR test-merge revision: `dbe5c140ffdb729e87e4bb4dfa795d76db32225f`.
- Actual [PR #20](https://github.com/gouluanjiang/MangaMonitor-AI/pull/20) merge and `v1.0.1` tag: `641d2edb6f9e6e362259ebe48da7e4cade346a19`.
- Final PR and automatically triggered main CI passed. The reviewed artifact, four public assets and installed resources were verified. Version `1.0.1 / 6446e1e`, normal startup, complete exit/restart, session restoration and preserved library/download/author records passed native checks.
- Original v1.0.0 release assets remain intact. Later documentation commits do not replace the application revision or the reviewed release payload.

See the [1.0.1 release record](RELEASE_1.0.1_2026-09-29.md) for CI links, hashes, publication and installation evidence. The [1.0.0 release record](RELEASE_1.0.0_2026-09-29.md) and [JM boundary contract](archive/desktop-development/JM_SEARCH_BOUNDARY_2026-09-29.md) retain the earlier all-author and correction boundaries.

## Known boundary and future work

2026-09-29 acceptance follow-up: the user accepted most of the browsing/download candidate and requested five targeted corrections: an opaque selection dock outside the scrolling canvas, full context-menu titles, Pica's explicit BL category variants, explicit AI-label filtering, and direct failed-cover retries including stale metadata. See [the batch contract](archive/desktop-development/BROWSING_DOWNLOAD_EXPERIENCE_2026-09-29.md). These corrections require their own CI and candidate acceptance. General typography/button/UI redesign is deferred for discussion after this batch; do not expand this fix into that redesign.

One source record still lacks usable metadata. Its scope remains explicitly partial while valid results remain available; this is not an unfinished product feature or a promise to recover missing website data. Source availability, unencountered failures and future website changes are not guaranteed by the completed acceptance.

No agreed V1 development item remains open. Continue with actual maintenance issues or newly approved requirements. The in-app updater is for later discussion; cloud monitoring stays disabled and `production_enabled=false` is unchanged. Do not restart cancelled matching, phone-list, classification-booklist or other historical proposals. The reader and integrated UI have already shipped.

## Implemented experience batch awaiting acceptance

The user approved the [browsing and download experience plan](archive/desktop-development/BROWSING_DOWNLOAD_EXPERIENCE_2026-09-29.md). Implementation is on `codex/browsing-download-experience` from `01274ab1`; [draft PR #23](https://github.com/gouluanjiang/MangaMonitor-AI/pull/23) records the current CI result and candidate revision. User acceptance remains pending. All manga browsing views preserve position for this run, including details and downloaded lists. This is a new maintenance batch, not part of the already accepted 1.0.1 payload. Do not merge, publish or replace the installed formal payload merely because the synthetic checks pass.

For this batch, the user explicitly removed the second confirmation for both single and batch downloads. Clicking download authorizes those selected works; source/session/root/revision checks, no-overwrite behavior, and download history remain. This current instruction supersedes historical requirements to show another download confirmation. No release or replacement of installed 1.0.1 has occurred.

## ASMR downloads (2026-12-10, awaiting live acceptance)

The user approved ASMR downloads on 2026-12-10 (gate section "2026-12-10 ASMR download review"). In a work's details, "下载" ticks files (recommended: the best-sounding version of each set of alternatives, its subtitles and extras), and "开始下载" authorizes exactly those files. Files go into one dedicated ASMR folder, chosen on first use (suggested: `ASMR下载` beside the comic library), one sub-folder per work. They never go into the comic library or inventory. The queue is under ASMR → 下载队列 and also at the bottom of the comic download queue; settings → 下载 holds the folder. Merge waits for the user's live test. Next steps: a local ASMR library page with offline playback and "已下载" badges, then filling in files a work adds later.

## Continuing development

The user additionally authorized the [author catalog coverage repair](archive/desktop-development/AUTHOR_CATALOG_COVERAGE_2026-09-29.md), followed by individual known-gap retests, saved-evidence cross-checks, both-source full checks of the current following list, continuous recent-feed supplementation and investigation of newly found discrepancies. The privately maintained acceptance list contains 28 works (the user's initial “8” was explicitly corrected to 28). That bounded verification campaign is complete as recorded above; user acceptance remains pending. Metadata observations may supplement the author catalog, but must not change ownership, download history or source pagination baselines. Real plans, account metadata and results stay outside Git.

- Use the canonical `MangaMonitor-AI` checkout and refresh current `main`, status and applicable instructions before editing. Retired dated worktrees and historical EXE paths are not continuation targets. The currently installed app remains the reviewed formal version.
- Read [AGENTS.md](../AGENTS.md) and [CONTRIBUTING.md](../CONTRIBUTING.md). Formal suites/builds run in CI; do not duplicate them locally or trigger full source scans for documentation maintenance.
- Preserve local data identity, verified ownership, source uncertainty and file-operation authority; apply the current download-click authorization described above. Apply the [download thaw gate](DOWNLOAD_EXECUTOR_THAW_GATE.md) when changing download behavior or authority.
- Private account, book, library, installation and cleanup evidence stays outside Git. Local cleanup receipts are not product payloads or public documentation.
- Repository organization changes documentation and navigation only. Do not rebuild, republish or replace 1.0.1 assets for these text changes.

## Historical evidence

- [Complete handoff through 2026-09-29](archive/DEVELOPMENT_HANDOFF_2026-09-29.md), including the 2026-09-15–29 development and acceptance trail.
- [Earlier handoff through 2026-09-15](archive/DEVELOPMENT_HANDOFF_ARCHIVE_2026-09-15.md).
- [Historical document index](archive/README.md), including the original cloud, assistant and matcher plans.

Historical draft/unmerged, pending-acceptance, temporary-path and waiting-for-push statements describe their original milestones and are superseded by this current entry.
