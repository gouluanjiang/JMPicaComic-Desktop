import type { LibraryItem, LibraryReference } from "./library-types.ts";
import type { Source } from "./source-types.ts";
import { compareNullableTime, sortByWorkDate } from "./work-dates.ts";
import {
  libraryReferences,
  libraryFilterMatches,
  libraryAddedAt,
} from "./library-matching.ts";
import type { LibraryFilter, LibrarySort } from "./library-matching.ts";

export const normalizeLibraryText = (value: string) =>
  value.normalize("NFKC").toLocaleLowerCase().trim();
export function parseLibraryReference(
  source: Source,
  input: string,
): LibraryReference | null {
  const value = input.trim();
  const workId =
    source === "JM" ? value.replace(/^JM/i, "") : value.toLowerCase();
  if (
    source === "JM"
      ? !/^[1-9]\d{0,19}$/.test(workId)
      : source !== "Pica" || !/^[a-f0-9]{24}$/.test(workId)
  )
    return null;
  return { source, workId };
}
function searchText(item: LibraryItem) {
  return normalizeLibraryText(
    [
      item.title,
      item.fileName,
      ...item.authors,
      ...item.tags,
      ...libraryReferences(item).map(({ source, workId }) =>
        source === "JM" ? `JM ${workId} JM${workId}` : `${source} ${workId}`,
      ),
    ].join(" "),
  );
}

/** Scope the lazy index to one immutable snapshot. Empty searches never build it. */
export function createLibrarySearch(items: LibraryItem[]) {
  const index: string[] = [];
  return (query: string) => {
    const terms = normalizeLibraryText(query).split(/\s+/).filter(Boolean);
    const matches: LibraryItem[] = [];
    const counts: Record<LibraryFilter, number> = {
      all: 0,
      owned: 0,
      review: 0,
    };
    for (let i = 0; i < items.length; i++) {
      const item = items[i];
      if (terms.length) {
        const text = (index[i] ??= searchText(item));
        if (!terms.every((term) => text.includes(term))) continue;
      }
      matches.push(item);
      counts[libraryFilterMatches(item, "owned") ? "owned" : "review"]++;
    }
    counts.all = matches.length;
    return { items: matches, counts };
  };
}

export function searchLibraryItems(items: LibraryItem[], query: string) {
  return createLibrarySearch(items)(query);
}

export function sortLibraryItems(
  items: LibraryItem[],
  sort: LibrarySort,
): LibraryItem[] {
  if (sort === "updated-asc" || sort === "updated-desc")
    return sortByWorkDate(items, (item) => item.versionUpdatedAt, sort);
  // Read each date once. Only tied rows (or a title sort) need a title key.
  const ascending = sort === "added-asc";
  return items
    .map((item) => ({
      item,
      time:
        sort === "title"
          ? null
          : sort === "modified"
            ? (item.modifiedAt ?? 0)
            : libraryAddedAt(item),
      title: undefined as string | undefined,
    }))
    .sort(
      (a, b) =>
        compareNullableTime(a.time, b.time, ascending) ||
        (a.title ??= normalizeLibraryText(a.item.title)).localeCompare(
          (b.title ??= normalizeLibraryText(b.item.title)),
        ) ||
        a.item.id.localeCompare(b.item.id),
    )
    .map(({ item }) => item);
}

export function filterLibraryItems(
  items: LibraryItem[],
  query: string,
  sort: LibrarySort = "title",
  filter: LibraryFilter = "all",
): LibraryItem[] {
  return sortLibraryItems(
    searchLibraryItems(items, query).items.filter((item) =>
      libraryFilterMatches(item, filter),
    ),
    sort,
  );
}
