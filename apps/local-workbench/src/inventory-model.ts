import type { LibraryItem, LibrarySnapshot } from "./library-types.ts";
import type { SourceWork } from "./source-types.ts";
import type { DownloadInventorySnapshot } from "./download-types.ts";

/** Explicit same-source download/review records plus current file presence. */
export interface InventoryMatch {
  kind: "owned" | "missing" | "unconfigured" | "unknown";
  items: LibraryItem[];
}
export const readableLibraryItem = (item: LibraryItem) =>
  item.state === "indexed" &&
  item.errorCode === null &&
  (item.pageCount ?? 0) > 0;
export const libraryItemStatus = (item: LibraryItem) =>
  readableLibraryItem(item) ? "已入库 · 电脑漫画库" : "文件待核对";
export const inventoryScopeNote =
  "按对应来源的下载记录、已核对旧库登记和实际文件统计；未登记的旧漫画可能显示“未入库”。";
// Snapshot arrays are replaced on updates. Index each one lazily so panels
// share lookups without retaining a closed library or an earlier inventory.
function snapshotLookup<T>(key: (row: T) => string) {
  const indexes = new WeakMap<readonly T[], Map<string, T>>();
  return (rows: readonly T[], id: string) => {
    let index = indexes.get(rows);
    if (!index) {
      index = new Map();
      for (const row of rows) index.set(key(row), row);
      indexes.set(rows, index);
    }
    return index.get(id);
  };
}
export const findLibraryItem = snapshotLookup<LibraryItem>((item) => item.id);
const findDownload = snapshotLookup<DownloadInventorySnapshot["items"][number]>(
  (item) => item.source + ":" + item.workId,
);
export function createInventoryMatcher(
  library: LibrarySnapshot | undefined,
  downloads: DownloadInventorySnapshot | undefined,
  downloadsReady = true,
  libraryReady = true,
) {
  return (
    work: Pick<SourceWork, "source" | "workId" | "title">,
  ): InventoryMatch => {
    if (!library?.rootId) return { kind: "unconfigured", items: [] };
    if (
      !libraryReady ||
      !downloadsReady ||
      !downloads ||
      downloads.rootId !== library.rootId ||
      library.phase === "error"
    )
      return { kind: "unknown", items: [] };
    const download = findDownload(
      downloads.items,
      work.source + ":" + work.workId,
    );
    const item =
      download && findLibraryItem(library.items, download.libraryEntryId);
    const items = item ? [item] : [];
    if (item?.errorCode === "LIBRARY_RECYCLE_RESULT_UNCERTAIN")
      return { kind: "unknown", items };
    if (
      item?.errorCode === "LIBRARY_RECYCLED" ||
      !download ||
      download.localFiles === "missing"
    )
      return { kind: "missing", items: [] };
    return {
      kind: download.localFiles === "present" ? "owned" : "unknown",
      items,
    };
  };
}
export const inventoryLabel = (match: InventoryMatch) =>
  ({
    owned: "已入库 · 电脑漫画库",
    missing: "未入库",
    unconfigured: "尚未设置漫画库",
    unknown: "入库状态待核实",
  })[match.kind];

export type InventoryFilter = "all" | "owned" | "missing" | "unknown";
export const inventoryFilterLabels: Record<InventoryFilter, string> = {
  all: "全部",
  owned: "已入库",
  missing: "未入库",
  unknown: "状态待核对",
};
/** Counts describe the entire search scope. Only visible, non-owned works
 * can enter the bulk selection, in their original order. */
export function filterInventory<T>(
  records: readonly T[],
  inventory: (record: T) => InventoryMatch,
  filter: InventoryFilter,
  allowSelection = true,
) {
  const counts: Record<InventoryFilter, number> = {
    all: records.length,
    owned: 0,
    missing: 0,
    unknown: 0,
  };
  const visible: T[] = [],
    selectable: T[] = [];
  for (const record of records) {
    const { kind } = inventory(record);
    const bucket = kind === "unconfigured" ? "unknown" : kind;
    counts[bucket]++;
    if (filter !== "all" && filter !== bucket) continue;
    visible.push(record);
    if (allowSelection && bucket !== "owned") selectable.push(record);
  }
  return { counts, visible, selectable };
}
