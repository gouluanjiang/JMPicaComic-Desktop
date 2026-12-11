import test from "node:test";
import assert from "node:assert/strict";
import {
  createQueueStore,
  defaultSelection,
  downloadErrorMessage,
  selectedBytes,
  validateDownloads,
  validateWorkDownloads,
} from "../src/asmr/asmr-download.ts";

let next = 1;
const file = (title, kind = "audio", size = 100) => ({
  type: "file",
  fileId: next++,
  kind,
  title,
  size,
  durationSeconds: null,
});
const folder = (title, children) => ({ type: "folder", title, children });
const ids = (tracks, selection) => {
  const names = [];
  const walk = (list, path) => {
    for (const track of list)
      if (track.type === "folder") walk(track.children, [...path, track.title]);
      else if (selection.has(track.fileId))
        names.push([...path, track.title].join("/"));
  };
  walk(tracks, []);
  return names;
};

test("the best-sounding version is ticked with its subtitles and extras", () => {
  const tracks = [
    folder("mp3", [file("01.mp3"), file("02.mp3"), file("01.mp3.vtt", "text")]),
    folder("wav", [file("01.wav"), file("02.wav"), file("01.wav.vtt", "text")]),
    folder("特典", [file("bonus.mp3")]),
    file("cover.jpg", "image"),
    file("readme.txt", "text"),
    file("PV.mp4", "video"),
    { ...file("missing.wav"), fileId: null },
    { ...file("unsized.wav"), size: null },
  ];
  assert.deepEqual(ids(tracks, defaultSelection(tracks, null)), [
    "wav/01.wav",
    "wav/02.wav",
    "wav/01.wav.vtt",
    "特典/bonus.mp3",
    "cover.jpg",
    "readme.txt",
    "PV.mp4",
  ]);
});

test("ties prefer a Chinese version, then the remembered sound effects", () => {
  const tracks = [
    folder("日本語", [file("01.wav"), file("02.wav")]),
    folder("中文", [
      folder("SEあり", [file("01.wav"), file("02.wav")]),
      folder("SEなし", [
        file("01.wav"),
        file("02.wav"),
        file("01.vtt", "text"),
      ]),
      file("中文说明.txt", "text"),
    ]),
  ];
  // The only subtitle is the one playback uses for the chosen version too.
  assert.deepEqual(ids(tracks, defaultSelection(tracks, null)), [
    "中文/SEあり/01.wav",
    "中文/SEあり/02.wav",
    "中文/SEなし/01.vtt",
    "中文/中文说明.txt",
  ]);
  assert.deepEqual(ids(tracks, defaultSelection(tracks, "without")), [
    "中文/SEなし/01.wav",
    "中文/SEなし/02.wav",
    "中文/SEなし/01.vtt",
    "中文/中文说明.txt",
  ]);
});

test("an unchosen top-level version leaves the folders' extras ticked", () => {
  const tracks = [
    file("01.mp3"),
    folder("flac", [file("01.flac"), file("scan.png", "image")]),
  ];
  assert.deepEqual(ids(tracks, defaultSelection(tracks, null)), [
    "flac/01.flac",
    "flac/scan.png",
  ]);
  const selection = defaultSelection(tracks, null);
  assert.equal(selectedBytes(tracks, selection), 200);
});

test("queue views are checked before use", () => {
  const task = {
    id: "a0000000000000001",
    workId: 3,
    code: "RJ01000003",
    title: "合成",
    folder: "RJ01000003 合成",
    phase: "paused",
    errorCode: null,
    filesDone: 1,
    filesTotal: 2,
    bytesDone: 10,
    bytesTotal: 20,
    createdAt: 1,
    updatedAt: 2,
    actions: ["resume", "abandon"],
  };
  const view = { root: "D:\\ASMR", suggestedRoot: null, tasks: [task] };
  assert.deepEqual(validateDownloads(view), view);
  for (const broken of [
    { ...view, tasks: [{ ...task, phase: "deleting" }] },
    { ...view, tasks: [{ ...task, actions: ["delete"] }] },
    { ...view, tasks: [{ ...task, bytesDone: -1 }] },
    { ...view, root: 5 },
    null,
  ])
    assert.throws(() => validateDownloads(broken), {
      code: "ASMR_RESPONSE_INVALID",
    });
  assert.throws(() =>
    validateWorkDownloads({
      savedFileIds: [1.5],
      queuedFileIds: [],
      root: null,
    }),
  );
  assert.equal(
    downloadErrorMessage({ code: "ASMR_TARGET_EXISTS" }),
    "作品文件夹里已有同名的不同文件，没有覆盖它。",
  );
  assert.equal(downloadErrorMessage(new Error("x")), "操作失败，请稍后重试。");
});

test("the queue store polls only while something is running", async () => {
  let phase = "downloading";
  let reads = 0;
  const store = createQueueStore(async () => {
    reads++;
    return {
      root: "D:\\ASMR",
      suggestedRoot: null,
      tasks: [
        {
          id: "a0000000000000001",
          workId: 3,
          code: "RJ01000003",
          title: "合成",
          folder: "f",
          phase,
          errorCode: null,
          filesDone: 0,
          filesTotal: 1,
          bytesDone: reads,
          bytesTotal: 10,
          createdAt: 1,
          updatedAt: 1,
          actions: [],
        },
      ],
    };
  }, 5);
  let changes = 0;
  const stop = store.subscribe(() => changes++);
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.ok(reads >= 3, `reads ${reads}`);
  phase = "paused";
  await new Promise((resolve) => setTimeout(resolve, 30));
  const settled = reads;
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.equal(reads, settled);
  assert.equal(store.getState().downloads.tasks[0].phase, "paused");
  assert.ok(changes >= 2);
  stop();
});
