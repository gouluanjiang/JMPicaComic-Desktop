import { useMemo } from "react";
import { filterInventory } from "./inventory-model.ts";
import type { InventoryFilter, InventoryMatch } from "./inventory-model.ts";
import { sourceWorkKey } from "./source-types.ts";
import type { SourceWork } from "./source-types.ts";

/** Shared by the ranking and recent-update panels. Selecting a card must
 * not rebuild the search results, inventory counts or browse anchors. */
export function useSourceList(
  works: SourceWork[],
  query: string,
  filter: InventoryFilter,
  inventory: (work: SourceWork) => InventoryMatch,
  selection: string[],
) {
  const terms = query.normalize("NFKC").toLocaleLowerCase().trim();
  const searched = useMemo(
    () =>
      terms
        ? works.filter((work) =>
            [work.title, ...work.authors]
              .join(" ")
              .normalize("NFKC")
              .toLocaleLowerCase()
              .includes(terms),
          )
        : works,
    [works, terms],
  );
  const results = useMemo(
    () => filterInventory(searched, inventory, filter),
    [searched, inventory, filter],
  );
  const itemKeys = useMemo(() => results.visible.map(sourceWorkKey), [results]);
  const selectionKeys = useMemo(() => new Set(selection), [selection]);
  const selected = useMemo(
    () =>
      selectionKeys.size
        ? results.selectable.filter((work) =>
            selectionKeys.has(sourceWorkKey(work)),
          )
        : [],
    [results, selectionKeys],
  );
  return { ...results, itemKeys, selectionKeys, selected, terms };
}
