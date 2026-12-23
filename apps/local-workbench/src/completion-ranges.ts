import { authorCatalogAt } from "./completion-runtime.ts";
import type { DiscoverySnapshot } from "./completion-types.ts";
import type { AuthorQueryPolicy, Source } from "./source-types.ts";

/** Source selection narrows the displayed totals, never the scope of the next check. */
export function summarizeRanges(
  all: DiscoverySnapshot["authors"],
  policies: AuthorQueryPolicy[],
  author: string,
  source: Source | "all",
) {
  const bySource: Record<Source, Map<string, AuthorQueryPolicy>> = {
    JM: new Map(),
    Pica: new Map(),
  };
  for (const policy of policies) {
    const index = bySource[policy.source];
    if (!index.has(policy.author)) index.set(policy.author, policy);
  }
  const ranges: DiscoverySnapshot["authors"] = [];
  let pendingScopes = 0,
    issueCount = 0,
    catalogScopes = 0,
    lastCheck = 0,
    lastFullCheck = 0;
  let allComplete = true,
    allPages = true,
    incremental = false;
  for (const range of all) {
    if (author && range.author !== author) continue;
    const done = range.state === "complete";
    if (!done) pendingScopes++;
    if (source !== "all" && range.source !== source) continue;
    ranges.push(range);
    issueCount += range.issueCount ?? 0;
    allComplete &&= done;
    incremental ||= range.lastCheckMode === "incremental";
    allPages &&=
      range.pagesComplete ?? (done && range.lastCheckMode !== "incremental");
    lastCheck = Math.max(
      lastCheck,
      range.lastCheckedAt ?? range.lastCompleteAt ?? range.lastAttemptAt ?? 0,
    );
    const policy = bySource[range.source].get(range.author);
    const at = authorCatalogAt(range, policy ? [policy] : []);
    if (at !== null) {
      catalogScopes++;
      lastFullCheck = Math.max(lastFullCheck, at);
    }
  }
  return {
    ranges,
    pendingScopes,
    issueCount,
    catalogScopes,
    lastCheck,
    lastFullCheck,
    allComplete: ranges.length > 0 && allComplete,
    allPages: ranges.length > 0 && allPages,
    incremental,
  };
}
