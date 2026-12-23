import {
  forwardRef,
  memo,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { ForwardedRef, ReactNode, Ref } from "react";
import type { BrowseAnchor } from "./browse-session.ts";
import { gridWindow } from "./source-grid-layout.ts";
export type GridAnchor = BrowseAnchor;
export interface SourceGridHandle {
  capture(preferred?: string): GridAnchor | null;
  restore(anchor: GridAnchor | null): void;
  isRestoring(): boolean;
}
interface Props<T> {
  items: T[];
  density: 5 | 7 | 9;
  itemKey(item: T): string;
  renderItem(item: T): ReactNode;
  testId?: string;
}
// Scrolling usually changes just one edge of the window. Keep the other
// rows mounted and skip their render callbacks until their inputs change.
function Row<T>({
  row,
  columns,
  rowHeight,
  items,
  itemKey,
  renderItem,
}: Pick<Props<T>, "items" | "itemKey" | "renderItem"> & {
  row: number;
  columns: number;
  rowHeight: number;
}) {
  return (
    <div
      className="source-virtual-row"
      data-columns={columns}
      style={{
        position: "absolute",
        top: row * rowHeight,
        left: 0,
        right: 0,
        display: "grid",
        gridTemplateColumns: "repeat(" + columns + ", minmax(0,1fr))",
        columnGap: "inherit",
      }}
    >
      {items.slice(row * columns, (row + 1) * columns).map((item) => {
        const key = itemKey(item);
        return (
          <div key={key} data-virtual-key={key}>
            {renderItem(item)}
          </div>
        );
      })}
    </div>
  );
}
const VirtualRow = memo(Row) as typeof Row;

// About four seconds at 60 Hz, well past any real row measurement.
const maxRestoreFrames = 240;
function Grid<T>(
  { items, density, itemKey, renderItem, testId = "source-grid" }: Props<T>,
  forwarded: ForwardedRef<SourceGridHandle>,
) {
  const element = useRef<HTMLDivElement>(null);
  const metrics = useRef({
    columns: density as number,
    rowHeight: 330,
    offset: 0,
    scroll: 0,
    viewport: 800,
    gap: 26,
    width: 0,
  });
  const [layout, setLayout] = useState(metrics.current);
  const published = useRef(metrics.current);
  const current = useRef({ items, itemKey });
  current.current = { items, itemKey };
  const pending = useRef<GridAnchor | null>(null);
  const restoreFrame = useRef(0);
  const measure = useRef<() => void>(() => {});
  const measuredRows = useRef(false);
  // A restore spans multiple animation frames. Recheck the last slot first,
  // because filtering or reordering may have moved the key between frames.
  const anchorIndex = useRef(-1);
  function locate(key: string) {
    const { items, itemKey } = current.current;
    const i = anchorIndex.current;
    if (i >= 0 && i < items.length && itemKey(items[i]) === key) return i;
    anchorIndex.current = items.findIndex((item) => itemKey(item) === key);
    return anchorIndex.current;
  }
  function capture(preferred?: string): GridAnchor | null {
    const main = element.current?.closest("main");
    const data = current.current;
    if (!main || !element.current || !data.items.length) return null;
    const value = metrics.current;
    const relative = main.scrollTop - value.offset;
    const preferredIndex = preferred ? locate(preferred) : -1;
    const firstRow = Math.max(
      0,
      Math.floor(Math.max(0, relative) / value.rowHeight),
    );
    // If only the tail of a row is visible and the next row fits, anchor the
    // complete row the user can see. Pinning the clipped row instead shifts
    // every following card by the stride increase when metadata makes rows taller.
    const completeRow =
      relative - firstRow * value.rowHeight > 0.5 &&
      (firstRow + 2) * value.rowHeight - value.gap - relative <=
        main.clientHeight
        ? firstRow + 1
        : firstRow;
    const row = Math.min(
      Math.floor((data.items.length - 1) / value.columns),
      preferredIndex >= 0
        ? Math.floor(preferredIndex / value.columns)
        : completeRow,
    );
    const index = preferredIndex >= 0 ? preferredIndex : row * value.columns;
    if (!pending.current) anchorIndex.current = index;
    return {
      key: data.itemKey(data.items[index]),
      index,
      offset: value.offset + row * value.rowHeight - main.scrollTop,
      atTop: main.scrollTop === 0,
    };
  }
  function restore(anchor: GridAnchor | null) {
    // locate() validates this slot before using it, including on later frames.
    if (anchor?.index !== undefined) anchorIndex.current = anchor.index;
    pending.current = anchor;
    cancelAnimationFrame(restoreFrame.current);
    let attempts = 0;
    let frames = 0;
    const settle = () => {
      if (!pending.current) return;
      measure.current();
      // Measurement updates metrics before React commits the matching extent.
      // A browser-clamped scroll on the old extent is not a restored anchor.
      attempts = applyAnchor(pending.current) ? attempts + 1 : 0;
      if (!pending.current) return;
      // An extent that never settles must not spin forever or keep blocking
      // position capture: keep the closest scroll and let the reader continue.
      if (attempts >= 4 || ++frames >= maxRestoreFrames) pending.current = null;
      else restoreFrame.current = requestAnimationFrame(settle);
    };
    applyAnchor(anchor);
    if (pending.current) restoreFrame.current = requestAnimationFrame(settle);
  }
  function cancelRestore() {
    pending.current = null;
    cancelAnimationFrame(restoreFrame.current);
  }
  function applyAnchor(anchor: GridAnchor | null): boolean {
    const root = element.current;
    const main = root?.closest("main");
    if (!anchor) return false;
    if (
      !root ||
      !main ||
      !root.getClientRects().length ||
      !root.clientWidth ||
      !main.clientHeight
    ) {
      cancelRestore();
      return false;
    }
    const index = anchor.atTop ? 0 : locate(anchor.key);
    if (index < 0 && !anchor.atTop) {
      cancelRestore();
      return false;
    }
    if (anchor.atTop) main.scrollTop = 0;
    if (anchor.atTop && !current.current.items.length) return true;
    const value = metrics.current;
    const height =
      Math.ceil(current.current.items.length / value.columns) * value.rowHeight;
    if (
      !measuredRows.current ||
      value.width <= 0 ||
      Math.abs(root.getBoundingClientRect().height - height) > 0.5
    ) {
      measure.current();
      return false;
    }
    const target = anchor.atTop
      ? 0
      : value.offset +
        Math.floor(index / value.columns) * value.rowHeight -
        anchor.offset;
    // A shorter list or a larger viewport can legitimately make the previous
    // offset unreachable. Clamp only after the complete measured extent exists.
    const scroll = Math.max(
      0,
      Math.min(main.scrollHeight - main.clientHeight, target),
    );
    main.scrollTop = scroll;
    measure.current();
    return Math.abs(main.scrollTop - scroll) <= 1;
  }
  useImperativeHandle(
    forwarded,
    () => ({
      capture,
      restore,
      isRestoring: () => pending.current !== null,
    }),
    [items, density],
  );
  useLayoutEffect(() => {
    const root = element.current;
    const main = root?.closest("main");
    if (!root || !main) return;
    let frame = 0;
    const observedRows = new Set<HTMLElement>();
    const publish = (next: typeof metrics.current) => {
      metrics.current = next;
      const previous = published.current;
      const count = current.current.items.length;
      const range = (value: typeof next) =>
        gridWindow(
          count,
          value.columns,
          value.rowHeight,
          value.scroll - value.offset,
          value.viewport,
        );
      const before = range(previous),
        after = range(next);
      // Commit subpixel changes when their cumulative extent matters to restore.
      if (
        previous.columns === next.columns &&
        before.first === after.first &&
        before.last === after.last &&
        Math.abs(before.height - after.height) <= 0.5
      )
        return;
      published.current = next;
      setLayout(next);
    };
    let needsMeasure = true;
    const update = () => {
      frame = 0;
      if (root.clientWidth === 0 || main.clientHeight === 0) return;
      // A late-wrapping header can move the grid without changing a row.
      // Read its origin even on the fast path, but skip all row measurements.
      const offset =
        main.scrollTop +
        root.getBoundingClientRect().top -
        main.getBoundingClientRect().top;
      if (!needsMeasure && measuredRows.current) {
        publish({ ...metrics.current, offset, scroll: main.scrollTop });
        return;
      }
      needsMeasure = false;
      const css = getComputedStyle(root);
      const columns = Math.max(
        1,
        css.gridTemplateColumns.split(" ").filter(Boolean).length,
      );
      const gap = parseFloat(css.rowGap) || 26;
      const columnGap = parseFloat(css.columnGap) || 16;
      const width = (root.clientWidth - columnGap * (columns - 1)) / columns;
      const rows = new Set(
        root.querySelectorAll<HTMLElement>(".source-virtual-row"),
      );
      for (const row of observedRows) {
        if (rows.has(row)) continue;
        observer.unobserve(row);
        observedRows.delete(row);
      }
      for (const row of rows) {
        if (observedRows.has(row)) continue;
        observer.observe(row);
        observedRows.add(row);
      }
      // A resize can commit the outer CSS columns before React commits each row.
      const measured = Math.max(
        0,
        ...Array.from(rows, (row) =>
          row.dataset.columns === String(columns)
            ? row.getBoundingClientRect().height
            : 0,
        ),
      );
      measuredRows.current = measured > 50;
      const geometryChanged =
        columns !== metrics.current.columns ||
        Math.abs(width - metrics.current.width) > 0.5;
      const candidateHeight =
        measured > 50 ? measured + gap : (width * 7) / 5 + 90 + gap;
      // This grid uses a uniform stride. Sampling only the first virtual row
      // lets small content-height differences change which row is sampled,
      // producing a resize/render loop even when the user is not scrolling.
      // Keep the largest observed stride for this width; a real resize can
      // shrink it again. Observe all mounted rows so no taller card overlaps.
      const rowHeight = geometryChanged
        ? candidateHeight
        : Math.max(metrics.current.rowHeight, candidateHeight);
      const resizeAnchor =
        (geometryChanged || rowHeight > metrics.current.rowHeight + 0.5) &&
        metrics.current.width > 0 &&
        !pending.current
          ? capture()
          : null;
      const next = {
        columns,
        gap,
        rowHeight,
        offset,
        scroll: main.scrollTop,
        viewport: main.clientHeight,
        width,
      };
      if (resizeAnchor) {
        const index = resizeAnchor.atTop ? 0 : locate(resizeAnchor.key);
        if (resizeAnchor.atTop) next.scroll = 0;
        else if (index >= 0)
          next.scroll = Math.max(
            0,
            offset +
              Math.floor(index / columns) * rowHeight -
              resizeAnchor.offset,
          );
      }
      publish(next);
      if (resizeAnchor) restore(resizeAnchor);
    };
    const scroll = () => {
      if (!frame) frame = requestAnimationFrame(update);
    };
    const schedule = () => {
      needsMeasure = true;
      scroll();
    };
    const cancelForScrollKey = (event: KeyboardEvent) => {
      if (
        [
          "ArrowUp",
          "ArrowDown",
          "PageUp",
          "PageDown",
          "Home",
          "End",
          " ",
        ].includes(event.key)
      )
        cancelRestore();
    };
    const cancelForPointerMove = (event: PointerEvent) => {
      if (event.buttons & 1) cancelRestore();
    };
    // Every DOM measurement is coalesced into a frame, never a synchronous layout-effect loop.
    measure.current = schedule;
    const observer = new ResizeObserver(schedule);
    observer.observe(root);
    observer.observe(main);
    if (root.parentElement && root.parentElement !== main)
      observer.observe(root.parentElement);
    main.addEventListener("scroll", scroll, { passive: true });
    // New user input takes precedence over the remaining layout-settling frames.
    main.addEventListener("wheel", cancelRestore, {
      passive: true,
      capture: true,
    });
    main.addEventListener("touchstart", cancelRestore, {
      passive: true,
      capture: true,
    });
    main.addEventListener("touchmove", cancelRestore, {
      passive: true,
      capture: true,
    });
    main.addEventListener("pointerdown", cancelRestore, {
      passive: true,
      capture: true,
    });
    main.addEventListener("keydown", cancelForScrollKey, true);
    window.addEventListener("pointermove", cancelForPointerMove, {
      passive: true,
      capture: true,
    });
    schedule();
    return () => {
      cancelAnimationFrame(frame);
      cancelRestore();
      measuredRows.current = false;
      measure.current = () => {};
      observer.disconnect();
      main.removeEventListener("scroll", scroll);
      main.removeEventListener("wheel", cancelRestore, true);
      main.removeEventListener("touchstart", cancelRestore, true);
      main.removeEventListener("touchmove", cancelRestore, true);
      main.removeEventListener("pointerdown", cancelRestore, true);
      main.removeEventListener("keydown", cancelForScrollKey, true);
      window.removeEventListener("pointermove", cancelForPointerMove, true);
    };
  }, [density]);
  useLayoutEffect(() => {
    // Window-only commits mount different rows without changing items. Update
    // their observers too; measurements remain coalesced into the next frame.
    measure.current();
    if (pending.current) applyAnchor(pending.current);
  });
  const range = gridWindow(
    items.length,
    layout.columns,
    layout.rowHeight,
    layout.scroll - layout.offset,
    layout.viewport,
  );
  const rows = [];
  for (let row = range.first; row < range.last; row++) rows.push(row);
  return (
    <div
      ref={element}
      className="source-grid source-virtual-grid"
      data-testid={testId}
      data-density={density}
      data-total-items={items.length}
      style={{ height: range.height, position: "relative" }}
    >
      {rows.map((row) => (
        <VirtualRow
          key={row}
          row={row}
          columns={layout.columns}
          rowHeight={layout.rowHeight}
          items={items}
          itemKey={itemKey}
          renderItem={renderItem}
        />
      ))}
    </div>
  );
}
export const VirtualSourceGrid = forwardRef(Grid) as <T>(
  props: Props<T> & { ref?: Ref<SourceGridHandle> },
) => ReactNode;
