import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { Icon } from "../icons.tsx";
import {
  actionLabels,
  asmrQueue,
  chooseRoot,
  controlDownload,
  defaultSelection,
  downloadable,
  downloadErrorMessage,
  fileIdsOf,
  phaseLabels,
  readDownloads,
  readWorkDownloads,
  selectedBytes,
  startDownload,
  adoptSuggestedRoot,
} from "./asmr-download.ts";
import type {
  AsmrDownloadAction,
  AsmrDownloads,
  AsmrDownloadTask,
} from "./asmr-download.ts";
import { sePreference } from "./asmr-player.ts";
import { formatSize } from "./asmr-types.ts";
import "./asmr-download.css";
import type { AsmrTrack } from "./asmr-types.ts";

type Marks = { saved: Set<number>; queued: Set<number> };

type PickProps = {
  depth: number;
  selected: ReadonlySet<number>;
  marks: Marks;
  onToggle(ids: number[], on: boolean): void;
};

/** Files that can still be ticked: listed with a size, not saved or queued. */
function open(tracks: AsmrTrack[], marks: Marks): number[] {
  return fileIdsOf(tracks).filter(
    (id) => !marks.saved.has(id) && !marks.queued.has(id),
  );
}

function FolderBox({
  track,
  ...props
}: PickProps & { track: Extract<AsmrTrack, { type: "folder" }> }) {
  const [expanded, setExpanded] = useState(props.depth === 0);
  const box = useRef<HTMLInputElement>(null);
  const ids = open(track.children, props.marks);
  const ticked = ids.filter((id) => props.selected.has(id)).length;
  useEffect(() => {
    if (box.current)
      box.current.indeterminate = ticked > 0 && ticked < ids.length;
  }, [ticked, ids.length]);
  return (
    <li className="asmr-folder" role="treeitem" aria-expanded={expanded}>
      <div className="asmr-pick-row asmr-pick-folder">
        <input
          ref={box}
          type="checkbox"
          aria-label={`选择文件夹 ${track.title}`}
          checked={ids.length > 0 && ticked === ids.length}
          disabled={ids.length === 0}
          onChange={(event) => props.onToggle(ids, event.target.checked)}
        />
        <button
          className="asmr-folder-toggle"
          onClick={() => setExpanded(!expanded)}
        >
          <Icon name={expanded ? "folder" : "arrow"} size={16} />
          <span className="asmr-track-title">{track.title}</span>
          <span className="asmr-track-meta">
            已选 {ticked}/{ids.length}
          </span>
        </button>
      </div>
      {expanded && (
        <PickTree tracks={track.children} {...props} depth={props.depth + 1} />
      )}
    </li>
  );
}

function PickTree({ tracks, ...props }: PickProps & { tracks: AsmrTrack[] }) {
  return (
    <ul className="asmr-tracks" role={props.depth === 0 ? "tree" : "group"}>
      {tracks.map((track, index) => {
        const key = `${index}:${track.title}`;
        if (track.type === "folder")
          return <FolderBox key={key} track={track} {...props} />;
        const id = track.fileId;
        const saved = id !== null && props.marks.saved.has(id);
        const queued = id !== null && props.marks.queued.has(id);
        const can = downloadable(track) && !saved && !queued;
        const note = saved
          ? "已下载"
          : queued
            ? "在队列中"
            : !downloadable(track)
              ? "不能下载"
              : null;
        return (
          <li key={key} role="treeitem">
            <label
              className={`asmr-pick-row asmr-track${can ? "" : " disabled"}`}
            >
              <input
                type="checkbox"
                aria-label={track.title}
                checked={can && props.selected.has(id!)}
                disabled={!can}
                onChange={(event) =>
                  props.onToggle([id!], event.target.checked)
                }
              />
              <span className="asmr-track-title">{track.title}</span>
              <span className="asmr-track-meta">
                {note ?? formatSize(track.size) ?? ""}
              </span>
            </label>
          </li>
        );
      })}
    </ul>
  );
}

/** Where ASMR files go, asked once before the first download. */
function RootChoice({
  onChosen,
  onCancel,
}: {
  onChosen(downloads: AsmrDownloads): void;
  onCancel(): void;
}) {
  const [suggested, setSuggested] = useState<string | null | undefined>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    readDownloads()
      .then((downloads) => setSuggested(downloads.suggestedRoot))
      .catch(() => setSuggested(null));
  }, []);
  const run = (choice: () => Promise<AsmrDownloads | null>) => {
    setBusy(true);
    setError(null);
    choice()
      .then((downloads) => {
        if (downloads) onChosen(downloads);
      })
      .catch((reason) => setError(downloadErrorMessage(reason)))
      .finally(() => setBusy(false));
  };
  return (
    <div
      className="asmr-download-root"
      role="group"
      aria-label="选择 ASMR 下载文件夹"
      data-testid="asmr-download-root"
    >
      <p>ASMR 文件会单独保存在一个文件夹里，每部作品一个子文件夹。</p>
      {suggested && (
        <p>
          建议位置：<code>{suggested}</code>
        </p>
      )}
      {error && (
        <p className="asmr-error" role="alert">
          {error}
        </p>
      )}
      <div className="asmr-play-buttons">
        {suggested && (
          <button
            className="asmr-primary-button"
            disabled={busy}
            onClick={() => run(adoptSuggestedRoot)}
          >
            使用这个文件夹
          </button>
        )}
        <button
          className="asmr-secondary-button"
          disabled={busy || suggested === undefined}
          onClick={() => run(chooseRoot)}
        >
          选择其他文件夹…
        </button>
        <button className="asmr-text-button" disabled={busy} onClick={onCancel}>
          取消
        </button>
      </div>
    </div>
  );
}

/** Tick files of one work and queue them. */
export function AsmrDownloadPicker({
  workId,
  tracks,
  onDone,
}: {
  workId: number;
  tracks: AsmrTrack[];
  onDone(queued: boolean): void;
}) {
  const [marks, setMarks] = useState<Marks | null>(null);
  const [root, setRoot] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [askRoot, setAskRoot] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let active = true;
    readWorkDownloads(workId)
      .then((value) => {
        if (!active) return;
        const next = {
          saved: new Set(value.savedFileIds),
          queued: new Set(value.queuedFileIds),
        };
        setMarks(next);
        setRoot(value.root);
        const preset = defaultSelection(tracks, sePreference());
        setSelected(
          new Set(
            [...preset].filter(
              (id) => !next.saved.has(id) && !next.queued.has(id),
            ),
          ),
        );
      })
      .catch((reason) => active && setError(downloadErrorMessage(reason)));
    return () => {
      active = false;
    };
  }, [workId, tracks]);
  const toggle = (ids: number[], on: boolean) =>
    setSelected((previous) => {
      const next = new Set(previous);
      for (const id of ids) {
        if (on) next.add(id);
        else next.delete(id);
      }
      return next;
    });
  const start = () => {
    setBusy(true);
    setError(null);
    startDownload(workId, [...selected])
      .then((downloads) => {
        asmrQueue.set(downloads);
        onDone(true);
      })
      .catch((reason) => {
        if (
          reason &&
          typeof reason === "object" &&
          (reason as { code?: unknown }).code === "ASMR_ROOT_REQUIRED"
        )
          setAskRoot(true);
        else setError(downloadErrorMessage(reason));
      })
      .finally(() => setBusy(false));
  };
  const available = marks ? open(tracks, marks) : [];
  const count = available.filter((id) => selected.has(id)).length;
  return (
    <div className="asmr-download-picker" data-testid="asmr-download-picker">
      {error && (
        <p className="asmr-error" role="alert">
          {error}
        </p>
      )}
      {!marks && !error && (
        <p className="asmr-muted" role="status">
          正在读取下载记录…
        </p>
      )}
      {marks && (
        <>
          <div className="asmr-pick-tools">
            <button
              className="asmr-text-button"
              onClick={() => setSelected(new Set(available))}
            >
              全选
            </button>
            <button
              className="asmr-text-button"
              onClick={() => setSelected(new Set())}
            >
              全不选
            </button>
            <button
              className="asmr-text-button"
              onClick={() =>
                setSelected(defaultSelection(tracks, sePreference()))
              }
            >
              推荐选择
            </button>
          </div>
          <PickTree
            tracks={tracks}
            depth={0}
            selected={selected}
            marks={marks}
            onToggle={toggle}
          />
          {askRoot ? (
            <RootChoice
              onChosen={(downloads) => {
                setAskRoot(false);
                setRoot(downloads.root);
                asmrQueue.set(downloads);
                start();
              }}
              onCancel={() => setAskRoot(false)}
            />
          ) : (
            <div className="asmr-pick-footer">
              <span>
                已选 {count} 个文件 ·{" "}
                {formatSize(selectedBytes(tracks, selected)) ?? "0 KB"}
                {root && (
                  <span className="asmr-track-meta" title={root}>
                    {" "}
                    保存到 {root}
                  </span>
                )}
              </span>
              <button
                className="asmr-primary-button"
                data-testid="asmr-download-start"
                disabled={busy || count === 0}
                onClick={start}
              >
                <Icon name="download" size={16} />
                开始下载
              </button>
              <button
                className="asmr-text-button"
                disabled={busy}
                onClick={() => onDone(false)}
              >
                取消
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

function percent(task: AsmrDownloadTask) {
  return task.bytesTotal > 0
    ? Math.min(100, Math.floor((task.bytesDone / task.bytesTotal) * 100))
    : task.phase === "downloaded"
      ? 100
      : 0;
}

function TaskRow({
  task,
  onOpen,
  onAction,
  busy,
}: {
  task: AsmrDownloadTask;
  onOpen?(workId: number): void;
  onAction(task: AsmrDownloadTask, action: AsmrDownloadAction): void;
  busy: boolean;
}) {
  const progress = percent(task);
  return (
    <li
      className={`asmr-download-task phase-${task.phase}`}
      data-testid="asmr-download-task"
    >
      <div className="asmr-download-head">
        {onOpen ? (
          <button
            className="asmr-download-title"
            onClick={() => onOpen(task.workId)}
          >
            <b>{task.code}</b> {task.title}
          </button>
        ) : (
          <span className="asmr-download-title">
            <b>{task.code}</b> {task.title}
          </span>
        )}
        <span className="asmr-download-phase">{phaseLabels[task.phase]}</span>
      </div>
      <div
        className="asmr-download-bar"
        role="progressbar"
        aria-label={`${task.code} 下载进度`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={progress}
      >
        <span style={{ width: `${progress}%` }} />
      </div>
      <div className="asmr-download-meta">
        <span>
          {task.filesDone}/{task.filesTotal} 个文件 ·{" "}
          {formatSize(task.bytesDone) ?? "0 KB"} /{" "}
          {formatSize(task.bytesTotal) ?? "0 KB"}
        </span>
        {task.errorCode && (
          <span className="asmr-download-error" role="alert">
            {downloadErrorMessage({ code: task.errorCode })}
          </span>
        )}
        <span className="asmr-download-actions">
          {task.actions.map((action) => (
            <button
              key={action}
              className="asmr-text-button"
              disabled={busy}
              title={
                action === "cleanup"
                  ? "删除这个任务留下的临时文件并移出列表"
                  : undefined
              }
              onClick={() => onAction(task, action)}
            >
              {actionLabels[action]}
            </button>
          ))}
        </span>
      </div>
    </li>
  );
}

/** The ASMR download queue, newest first. */
export function AsmrDownloadQueue({
  onOpen,
  compact = false,
}: {
  onOpen?(workId: number): void;
  /** On the comic download page: shown only when there are tasks. */
  compact?: boolean;
}) {
  const { downloads, error } = useSyncExternalStore(
    asmrQueue.subscribe,
    asmrQueue.getState,
  );
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const act = (task: AsmrDownloadTask, action: AsmrDownloadAction) => {
    if (
      action === "abandon" &&
      !window.confirm(
        `放弃下载 ${task.code}？已保存的文件不受影响，临时文件保留到你选择清理。`,
      )
    )
      return;
    setBusy(true);
    setActionError(null);
    controlDownload(task.id, action)
      .then((value) => asmrQueue.set(value))
      .catch((reason) => setActionError(downloadErrorMessage(reason)))
      .finally(() => setBusy(false));
  };
  const change = () => {
    setActionError(null);
    chooseRoot()
      .then((value) => value && asmrQueue.set(value))
      .catch((reason) => setActionError(downloadErrorMessage(reason)));
  };
  const tasks = downloads?.tasks ?? [];
  if (compact && tasks.length === 0) return null;
  return (
    <section className="asmr-download-queue" data-testid="asmr-download-queue">
      {compact && <h2 className="asmr-download-heading">ASMR 下载</h2>}
      {!compact && downloads && (
        <p className="asmr-download-rootline">
          {downloads.root ? (
            <>
              保存到 <code>{downloads.root}</code>
            </>
          ) : (
            "还没有选择 ASMR 下载文件夹；第一次下载时会询问。"
          )}
          <button className="asmr-text-button" onClick={change}>
            {downloads.root ? "更改文件夹" : "选择文件夹"}
          </button>
        </p>
      )}
      {(error || actionError) && (
        <p className="asmr-error" role="alert">
          {actionError ?? error}
        </p>
      )}
      {!downloads && !error && (
        <p className="asmr-muted" role="status">
          正在读取下载队列…
        </p>
      )}
      {downloads && tasks.length === 0 && (
        <p className="asmr-muted">
          还没有 ASMR 下载。打开一部作品，在“文件”旁点“下载”即可勾选文件。
        </p>
      )}
      {tasks.length > 0 && (
        <ul className="asmr-download-list">
          {tasks.map((task) => (
            <TaskRow
              key={task.id}
              task={task}
              onOpen={onOpen}
              onAction={act}
              busy={busy}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

/** The ASMR card in download settings. */
export function AsmrDownloadSettings() {
  const { downloads } = useSyncExternalStore(
    asmrQueue.subscribe,
    asmrQueue.getState,
  );
  const [error, setError] = useState<string | null>(null);
  return (
    <section
      className="settings-card"
      aria-labelledby="asmr-download-settings-title"
      data-testid="asmr-download-settings"
    >
      <h2 id="asmr-download-settings-title">ASMR 下载</h2>
      <p className="settings-copy">
        在 ASMR 作品详情里勾选文件下载。ASMR 文件单独保存，不进漫画库。
      </p>
      <dl className="settings-facts">
        <div>
          <dt>保存位置</dt>
          <dd>
            {downloads?.root ?? "未选择；第一次下载时询问，建议放在漫画库旁边"}
          </dd>
        </div>
        <div>
          <dt>当前执行方式</dt>
          <dd>一次处理一部作品，文件依次下载，核对大小后保存</dd>
        </div>
        <div>
          <dt>关闭再打开</dt>
          <dd>未完成任务暂停，点击继续后接着下载</dd>
        </div>
        <div>
          <dt>已有文件</dt>
          <dd>同名的不同文件不会被覆盖</dd>
        </div>
      </dl>
      {error && (
        <p className="settings-help" role="alert">
          {error}
        </p>
      )}
      <button
        className="button secondary"
        onClick={() => {
          setError(null);
          chooseRoot()
            .then((value) => value && asmrQueue.set(value))
            .catch((reason) => setError(downloadErrorMessage(reason)));
        }}
      >
        {downloads?.root ? "更改 ASMR 文件夹" : "选择 ASMR 文件夹"}
      </button>
    </section>
  );
}
