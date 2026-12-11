// ASMR downloads: which files to tick by default, the queue as the native
// side reports it, and the calls that change it. The renderer sends only
// work and file ids; addresses and paths stay native.

import { invokeDesktop } from "../runtime.ts";
import { extensionOf, isSubtitle, playGroups, seKind } from "./asmr-media.ts";
import type { PlayGroup, SePreference } from "./asmr-media.ts";
import type { AsmrFile, AsmrTrack } from "./asmr-types.ts";

export type AsmrDownloadPhase =
  | "queued"
  | "downloading"
  | "verifying"
  | "saving"
  | "paused"
  | "error"
  | "downloaded"
  | "abandoned";

export type AsmrDownloadAction =
  "pause" | "resume" | "retry" | "abandon" | "cleanup" | "reveal";

export type AsmrDownloadTask = {
  id: string;
  workId: number;
  code: string;
  title: string;
  folder: string;
  phase: AsmrDownloadPhase;
  errorCode: string | null;
  filesDone: number;
  filesTotal: number;
  bytesDone: number;
  bytesTotal: number;
  createdAt: number;
  updatedAt: number;
  actions: AsmrDownloadAction[];
};

export type AsmrDownloads = {
  root: string | null;
  suggestedRoot: string | null;
  tasks: AsmrDownloadTask[];
};

export type AsmrWorkDownloads = {
  savedFileIds: number[];
  queuedFileIds: number[];
  root: string | null;
};

const phases = new Set<string>([
  "queued",
  "downloading",
  "verifying",
  "saving",
  "paused",
  "error",
  "downloaded",
  "abandoned",
]);
const actionNames = new Set<string>([
  "pause",
  "resume",
  "retry",
  "abandon",
  "cleanup",
  "reveal",
]);

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const count = (value: unknown) =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
const text = (value: unknown, limit: number) =>
  typeof value === "string" && value.length <= limit;
const nullableText = (value: unknown, limit: number) =>
  value === null || text(value, limit);

function invalid(): never {
  throw { code: "ASMR_RESPONSE_INVALID" };
}

function validateTask(value: unknown): AsmrDownloadTask {
  if (
    !isRecord(value) ||
    !text(value.id, 32) ||
    !count(value.workId) ||
    !text(value.code, 32) ||
    !text(value.title, 500) ||
    !text(value.folder, 200) ||
    !phases.has(value.phase as string) ||
    !nullableText(value.errorCode, 64) ||
    !count(value.filesDone) ||
    !count(value.filesTotal) ||
    !count(value.bytesDone) ||
    !count(value.bytesTotal) ||
    !count(value.createdAt) ||
    !count(value.updatedAt) ||
    !Array.isArray(value.actions) ||
    !value.actions.every((action) => actionNames.has(action as string))
  )
    invalid();
  return value as AsmrDownloadTask;
}

export function validateDownloads(value: unknown): AsmrDownloads {
  if (
    !isRecord(value) ||
    !nullableText(value.root, 4096) ||
    !nullableText(value.suggestedRoot, 4096) ||
    !Array.isArray(value.tasks) ||
    value.tasks.length > 2000
  )
    invalid();
  return {
    root: value.root as string | null,
    suggestedRoot: value.suggestedRoot as string | null,
    tasks: value.tasks.map(validateTask),
  };
}

export function validateWorkDownloads(value: unknown): AsmrWorkDownloads {
  const ids = (list: unknown) =>
    Array.isArray(list) && list.length <= 10_000 && list.every(count);
  if (
    !isRecord(value) ||
    !ids(value.savedFileIds) ||
    !ids(value.queuedFileIds) ||
    !nullableText(value.root, 4096)
  )
    invalid();
  return value as AsmrWorkDownloads;
}

export function readDownloads(): Promise<AsmrDownloads> {
  return invokeDesktop("asmr_downloads_read", {}).then(validateDownloads);
}

export function readWorkDownloads(workId: number): Promise<AsmrWorkDownloads> {
  return invokeDesktop("asmr_download_work", { workId }).then(
    validateWorkDownloads,
  );
}

export function adoptSuggestedRoot(): Promise<AsmrDownloads> {
  return invokeDesktop("asmr_download_root_suggested", {}).then(
    validateDownloads,
  );
}

/** Null when the folder dialog was cancelled. */
export function chooseRoot(): Promise<AsmrDownloads | null> {
  return invokeDesktop("asmr_download_root_choose", {}).then((value) =>
    value === null ? null : validateDownloads(value),
  );
}

export function startDownload(
  workId: number,
  fileIds: number[],
): Promise<AsmrDownloads> {
  return invokeDesktop("asmr_download_start", { workId, fileIds }).then(
    validateDownloads,
  );
}

export function controlDownload(
  taskId: string,
  action: AsmrDownloadAction,
): Promise<AsmrDownloads> {
  return invokeDesktop("asmr_download_control", { taskId, action }).then(
    validateDownloads,
  );
}

export const downloadMessages: Record<string, string> = {
  ASMR_ROOT_REQUIRED: "请先选择 ASMR 下载文件夹。",
  ASMR_ROOT_INVALID: "这个文件夹不能用来保存 ASMR。",
  ASMR_ROOT_UNAVAILABLE: "打不开 ASMR 下载文件夹，请确认磁盘已连接。",
  ASMR_ROOT_CHANGED: "ASMR 下载文件夹被移动或替换了，请重新选择。",
  ASMR_ROOT_BUSY: "还有没完成的 ASMR 下载，完成或放弃后才能换文件夹。",
  ASMR_TASK_EXISTS: "这部作品已有未完成的下载，请先在下载队列里处理。",
  ASMR_ALREADY_DOWNLOADED: "勾选的文件都已经下载过了。",
  ASMR_QUEUE_FULL: "下载记录太多了，请先清理已放弃的任务。",
  ASMR_INVALID_INPUT: "勾选的文件在网站上找不到或不能下载。",
  ASMR_FILE_GONE: "网站上已经没有这个文件了。",
  ASMR_SOURCE_CHANGED: "网站上的文件变了，请放弃后重新下载。",
  ASMR_TARGET_EXISTS: "作品文件夹里已有同名的不同文件，没有覆盖它。",
  ASMR_TARGET_BLOCKED: "作品文件夹里有同名的东西挡住了保存位置。",
  ASMR_STAGING_MISSING: "临时文件不见了，请放弃后重新下载。",
  ASMR_STAGING_CHANGED: "临时文件被改动过，请放弃后重新下载。",
  ASMR_SIZE_MISMATCH: "下载的文件大小不对，请重试。",
  ASMR_RANGE_UNSUPPORTED: "网站不支持断点续传这个文件。",
  ASMR_NETWORK: "网络连接失败，请稍后重试。",
  ASMR_RATE_LIMITED: "请求太频繁，请稍后重试。",
  ASMR_REQUEST_FAILED: "网站暂时无法下载，请稍后重试。",
  ASMR_REFUSED: "网站拒绝了下载，请稍后重试。",
  ASMR_NOT_FOUND: "网站上找不到这个文件。",
  ASMR_ACTION_UNAVAILABLE: "这个任务现在不能这样操作。",
  ASMR_TASK_MISSING: "这个下载任务已经不存在。",
  DOWNLOAD_WRITE_FAILED: "写入磁盘失败，请检查剩余空间。",
  LIBRARY_REVEAL_FAILED: "打不开文件夹。",
};

export function downloadErrorMessage(reason: unknown): string {
  const code =
    reason && typeof reason === "object" && "code" in reason
      ? (reason as { code: unknown }).code
      : undefined;
  return (
    (typeof code === "string" && downloadMessages[code]) ||
    "操作失败，请稍后重试。"
  );
}

export const phaseLabels: Record<AsmrDownloadPhase, string> = {
  queued: "排队中",
  downloading: "下载中",
  verifying: "校验中",
  saving: "保存中",
  paused: "已暂停",
  error: "出错",
  downloaded: "已下载",
  abandoned: "已放弃",
};

export const actionLabels: Record<AsmrDownloadAction, string> = {
  pause: "暂停",
  resume: "继续",
  retry: "重试",
  abandon: "放弃",
  cleanup: "清理",
  reveal: "打开文件夹",
};

// ---------------------------------------------------------------------------
// Default selection.

type Located = { file: AsmrFile; path: string[] };

function flatten(tracks: AsmrTrack[], path: string[] = []): Located[] {
  return tracks.flatMap((track) =>
    track.type === "folder"
      ? flatten(track.children, [...path, track.title])
      : [{ file: track, path }],
  );
}

/** A file can be downloaded when the site lists its id and size. */
export const downloadable = (file: AsmrFile) =>
  file.fileId !== null && file.size !== null;

const stem = (title: string) => {
  const dot = title.lastIndexOf(".");
  return (dot > 0 ? title.slice(0, dot) : title).toLowerCase();
};

const losslessFormats = new Set(["wav", "flac", "aiff", "aif", "ape", "alac"]);
const lossyGood = new Set(["m4a", "aac", "ogg", "opus", "mp4", "mkv", "webm"]);

/** Higher is better sound: lossless, then other formats, then MP3. */
export function qualityOf(group: PlayGroup): number {
  const formats = group.items.map((item) => extensionOf(item.title));
  if (formats.every((format) => losslessFormats.has(format))) return 3;
  if (formats.every((format) => format === "mp3")) return 1;
  return formats.some((format) => losslessFormats.has(format)) ||
    formats.some((format) => lossyGood.has(format))
    ? 2
    : 1;
}

const chineseHint =
  /中文|中字|汉化|漢化|简体|簡体|繁體|繁体|中国語|chs|cht|chinese/i;

/**
 * Version folders that hold the same tracks (two of them share a file name
 * apart from the extension) are alternatives; one of each set is ticked:
 * best sound first, then a Chinese version, then the remembered sound-effect
 * choice, then the first listed.
 */
export function chooseVersions(
  groups: PlayGroup[],
  preference: SePreference,
): { chosen: PlayGroup[]; alternatives: PlayGroup[] } {
  const stems = groups.map(
    (group) => new Set(group.items.map((item) => stem(item.title))),
  );
  const parent = groups.map((_, index) => index);
  const find = (index: number): number =>
    parent[index] === index ? index : (parent[index] = find(parent[index]));
  for (let a = 0; a < groups.length; a++)
    for (let b = a + 1; b < groups.length; b++)
      if ([...stems[a]].some((name) => stems[b].has(name)))
        parent[find(b)] = find(a);
  const sets = new Map<number, PlayGroup[]>();
  groups.forEach((group, index) => {
    const root = find(index);
    sets.set(root, [...(sets.get(root) ?? []), group]);
  });
  const chosen: PlayGroup[] = [];
  const alternatives: PlayGroup[] = [];
  for (const set of sets.values()) {
    const rank = (group: PlayGroup) =>
      qualityOf(group) * 100 +
      (chineseHint.test(group.path.join("/")) ? 10 : 0) +
      (preference !== null && seKind(group) === preference ? 1 : 0);
    const best = set.reduce((top, group) =>
      rank(group) > rank(top) ? group : top,
    );
    chosen.push(best);
    if (set.length > 1) alternatives.push(...set.filter((g) => g !== best));
  }
  return { chosen, alternatives };
}

const under = (path: string[], folder: string[]) =>
  folder.length <= path.length &&
  folder.every((part, index) => part === path[index]);

/**
 * File ids ticked when a work's file list opens for download: the chosen
 * version of each set of alternatives, every subtitle that belongs to a
 * chosen file or lies outside the other versions, and other files (images,
 * text) outside the folders of versions not chosen.
 */
export function defaultSelection(
  tracks: AsmrTrack[],
  preference: SePreference,
): Set<number> {
  const files = flatten(tracks).filter((entry) => downloadable(entry.file));
  const groups = playGroups(tracks)
    .map((group) => ({
      ...group,
      items: group.items.filter((item) =>
        files.some((entry) => entry.file.fileId === item.fileId),
      ),
    }))
    .filter((group) => group.items.length > 0);
  const { chosen, alternatives } = chooseVersions(groups, preference);
  const selected = new Set<number>();
  const chosenSubtitles = new Set<number>();
  for (const group of chosen)
    for (const item of group.items) {
      selected.add(item.fileId);
      if (item.subtitleFileId !== null)
        chosenSubtitles.add(item.subtitleFileId);
    }
  const media = new Set(groups.flatMap((g) => g.items.map((i) => i.fileId)));
  // A folder of an unchosen version, unless a chosen version lives below it.
  // Top-level files of an unchosen version leave the folders alone.
  const holds = (group: PlayGroup, path: string[]) =>
    group.path.length === 0 ? path.length === 0 : under(path, group.path);
  const skipped = (path: string[]) =>
    alternatives.some((group) => holds(group, path)) &&
    !chosen.some((group) => group.path.length > 0 && under(path, group.path));
  for (const { file, path } of files) {
    const id = file.fileId!;
    if (media.has(id)) continue;
    if (chosenSubtitles.has(id)) selected.add(id);
    else if (!skipped(path)) selected.add(id);
  }
  // Subtitles stay ticked only for files that are ticked or not media at all.
  for (const { file } of files)
    if (isSubtitle(file) && !chosenSubtitles.has(file.fileId!)) {
      const target = files.find(
        (entry) =>
          media.has(entry.file.fileId!) &&
          stem(file.title) === entry.file.title.toLowerCase(),
      );
      if (target && !selected.has(target.file.fileId!))
        selected.delete(file.fileId!);
    }
  return selected;
}

/** Every downloadable file id below the given tracks. */
export function fileIdsOf(tracks: AsmrTrack[]): number[] {
  return flatten(tracks)
    .filter((entry) => downloadable(entry.file))
    .map((entry) => entry.file.fileId!);
}

export function selectedBytes(
  tracks: AsmrTrack[],
  selected: ReadonlySet<number>,
): number {
  return flatten(tracks).reduce(
    (total, { file }) =>
      file.fileId !== null && selected.has(file.fileId) && file.size !== null
        ? total + file.size
        : total,
    0,
  );
}

// ---------------------------------------------------------------------------
// A polling store for the queue: fast while something runs, idle otherwise.

type Listener = () => void;

export type QueueState = {
  downloads: AsmrDownloads | null;
  error: string | null;
};

const active = (downloads: AsmrDownloads | null) =>
  downloads?.tasks.some((task) =>
    ["queued", "downloading", "verifying", "saving"].includes(task.phase),
  ) ?? false;

export function createQueueStore(
  read: () => Promise<AsmrDownloads> = readDownloads,
  interval = 1000,
) {
  let state: QueueState = { downloads: null, error: null };
  const listeners = new Set<Listener>();
  let timer: ReturnType<typeof setTimeout> | null = null;
  let reading = false;
  let generation = 0;
  const emit = () => listeners.forEach((listener) => listener());
  const schedule = () => {
    if (timer !== null || listeners.size === 0 || !active(state.downloads))
      return;
    timer = setTimeout(() => {
      timer = null;
      void refresh();
    }, interval);
  };
  const set = (downloads: AsmrDownloads) => {
    generation++;
    if (JSON.stringify(downloads) !== JSON.stringify(state.downloads)) {
      state = { downloads, error: null };
      emit();
    } else if (state.error !== null) {
      state = { ...state, error: null };
      emit();
    }
    schedule();
  };
  async function refresh() {
    if (reading) return;
    reading = true;
    const started = generation;
    try {
      const downloads = await read();
      if (started === generation) set(downloads);
    } catch (reason) {
      state = { ...state, error: downloadErrorMessage(reason) };
      emit();
    } finally {
      reading = false;
    }
  }
  return {
    getState: () => state,
    subscribe(listener: Listener) {
      listeners.add(listener);
      if (listeners.size === 1) void refresh();
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0 && timer !== null) {
          clearTimeout(timer);
          timer = null;
        }
      };
    },
    refresh,
    /** A result of a change; shown at once and polling resumes if needed. */
    set,
  };
}

export const asmrQueue = createQueueStore();
