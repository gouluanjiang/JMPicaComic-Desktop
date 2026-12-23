import test from "node:test";
import assert from "node:assert/strict";
import {
  createInventoryMatcher,
  filterInventory,
} from "../src/inventory-model.ts";
import {
  LibraryController,
  createLibraryAdapter,
} from "../src/library-runtime.ts";
import { emptyLibrary } from "../src/library-types.ts";

const rootId = "a".repeat(64),
  entryId = "b".repeat(64);
const work = { source: "JM", workId: "123", title: "Source title" };
const item = {
  id: entryId,
  relativePath: "Renamed.zip",
  fileName: "Renamed.zip",
  format: "zip",
  title: "Renamed",
  authors: [],
  description: null,
  tags: [],
  bytes: 100,
  modifiedAt: 1,
  pageCount: 2,
  coverAvailable: false,
  state: "indexed",
  errorCode: null,
  sourceRef: { source: "JM", workId: "123" },
  identityEvidence: "metadata",
};
const snapshot = (items = [item]) => ({
  ...emptyLibrary(),
  revision: 1,
  rootId,
  rootPath: "C:\\Synthetic",
  generation: 1,
  phase: "complete",
  freshness: "live",
  items,
  visited: items.length,
  updatedAt: 1,
});

const receipt = (state = "present") => ({
  revision: 1,
  libraryRevision: 1,
  rootId,
  items: [
    { source: "JM", workId: "123", libraryEntryId: entryId, localFiles: state },
  ],
});
test("only explicit same-source inventory evidence grants ownership; metadata, title and legacy links do not", () => {
  assert.equal(
    createInventoryMatcher(snapshot(), { ...receipt(), items: [] })(work).kind,
    "missing",
  );
  assert.equal(
    createInventoryMatcher(snapshot(), receipt())(work).kind,
    "owned",
  );
  assert.equal(
    createInventoryMatcher(
      snapshot(),
      receipt(),
    )({ ...work, source: "Pica", workId: "0123456789abcdef01234567" }).kind,
    "missing",
  );
  assert.equal(
    createInventoryMatcher(snapshot(), receipt("missing"))(work).kind,
    "missing",
  );
  for (const state of ["incomplete", "unavailable"])
    assert.equal(
      createInventoryMatcher(snapshot(), receipt(state))(work).kind,
      "unknown",
    );
  assert.equal(
    createInventoryMatcher(snapshot(), receipt(), false)(work).kind,
    "unknown",
  );
  assert.equal(
    createInventoryMatcher(snapshot(), {
      ...receipt(),
      rootId: "c".repeat(64),
    })(work).kind,
    "unknown",
  );
  assert.equal(
    createInventoryMatcher({ ...snapshot(), phase: "paused" }, receipt())(work)
      .kind,
    "owned",
  );
  assert.equal(
    createInventoryMatcher(emptyLibrary(), receipt())(work).kind,
    "unconfigured",
  );
});

test("explicit mapping picker is scoped; cancellation preserves state and successful import starts one new catalog scan", async () => {
  const calls = [];
  let cancel = true;
  const adapter = createLibraryAdapter({
    native: true,
    invoke: async (command, args) => {
      calls.push({ command, args });
      if (command === "library_read") return snapshot();
      if (command === "library_import_paths")
        return cancel
          ? null
          : {
              snapshot: { ...snapshot(), revision: 2, phase: "paused" },
              mapped: 2,
              associated: 1,
              unchanged: 0,
            };
      if (command === "library_scan")
        return { ...snapshot(), revision: 3, generation: 2 };
      throw new Error("Unexpected command");
    },
  });
  const controller = new LibraryController(adapter);
  await controller.read();
  await controller.importPaths();
  assert.deepEqual(controller.getState().snapshot, snapshot());
  assert.equal(calls.filter((v) => v.command === "library_scan").length, 0);
  cancel = false;
  await controller.importPaths();
  assert.equal(controller.getState().snapshot.generation, 2);
  assert.deepEqual(
    calls
      .filter((v) => v.command === "library_import_paths")
      .map((v) => v.args),
    [
      { rootId, generation: 1 },
      { rootId, generation: 1 },
    ],
  );
  assert.deepEqual(
    calls.filter((v) => v.command === "library_scan").map((v) => v.args),
    [{ rootId, generation: 1, action: "start" }],
  );
  controller.dispose();
});

test("failed mapping does not start a scan or discard existing entries", async () => {
  const calls = [];
  const adapter = createLibraryAdapter({
    native: true,
    invoke: async (command) => {
      calls.push(command);
      if (command === "library_read") return snapshot();
      throw { code: "LIBRARY_MIGRATION_FILE_CHANGED" };
    },
  });
  const controller = new LibraryController(adapter);
  await controller.read();
  await controller.importPaths();
  assert.deepEqual(controller.getState().snapshot, snapshot());
  assert.match(controller.getState().error, /不一致/);
  assert.deepEqual(calls, ["library_read", "library_import_paths"]);
  controller.dispose();
});

test("one inventory pass keeps uncertainty, selection order and counts independent of the current filter", () => {
  const records = [
    "missing",
    "unknown",
    "owned",
    "unconfigured",
    "owned",
    "missing",
  ];
  const filters = {
    all: records,
    owned: ["owned", "owned"],
    missing: ["missing", "missing"],
    unknown: ["unknown", "unconfigured"],
  };
  for (const [filter, expected] of Object.entries(filters)) {
    let calls = 0;
    const { counts, visible, selectable } = filterInventory(
      records,
      (kind) => {
        calls++;
        return { kind, items: [] };
      },
      filter,
    );
    assert.equal(calls, records.length);
    assert.deepEqual(counts, { all: 6, owned: 2, missing: 2, unknown: 2 });
    assert.deepEqual(visible, expected);
    assert.deepEqual(
      selectable,
      expected.filter((kind) => kind !== "owned"),
    );
  }
  assert.deepEqual(
    filterInventory(records, (kind) => ({ kind, items: [] }), "all", false)
      .selectable,
    [],
  );
});

test("panels reuse immutable library indexes and reject stale evidence after refresh or directory change", () => {
  let itemReads = 0,
    downloadReads = 0;
  const files = snapshot([
    {
      ...item,
      get id() {
        itemReads++;
        return entryId;
      },
    },
  ]);
  const downloads = receipt();
  downloads.items = [
    {
      ...downloads.items[0],
      get workId() {
        downloadReads++;
        return "123";
      },
    },
  ];
  for (let i = 0; i < 5; i++) {
    assert.equal(createInventoryMatcher(files, downloads)(work).kind, "owned");
  }
  assert.equal(itemReads, 1);
  assert.equal(downloadReads, 1);
  const recycled = snapshot([{ ...item, errorCode: "LIBRARY_RECYCLED" }]);
  assert.equal(
    createInventoryMatcher(recycled, downloads)(work).kind,
    "missing",
  );
  assert.equal(
    createInventoryMatcher(
      { ...files, rootId: "c".repeat(64) },
      downloads,
    )(work).kind,
    "unknown",
  );
  assert.equal(
    createInventoryMatcher(files, receipt("unavailable"))(work).kind,
    "unknown",
  );
});
