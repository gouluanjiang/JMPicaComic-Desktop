import { useCallback, useEffect, useRef, useState } from "react";
import type { SourceAdapter, SourceScope, SourceWork } from "./source-types.ts";
import { sourceWorkKey } from "./source-types.ts";
import { useCoverRetry } from "./cover-retry.tsx";
import { getCoverCache, coverErrorMessage } from "./source-cover-cache.ts";
import { observeCover } from "./cover-visibility.ts";
import type { CoverPriority } from "./cover-scheduler.ts";
import type { CoverLease, CoverResult } from "./source-cover-cache.ts";

interface SourceCoverProps {
  adapter: SourceAdapter;
  scope: SourceScope;
  work: SourceWork;
  retryVersion?: number;
  resolveMissing?: boolean;
}
export function SourceCover({
  adapter,
  scope,
  work,
  retryVersion = 0,
  resolveMissing = false,
}: SourceCoverProps) {
  const container = useRef<HTMLDivElement>(null);
  const cache = getCoverCache(adapter);
  const identity = JSON.stringify([scope.source, scope.sessionId, work.workId]);
  const [retryState, setRetryState] = useState({ identity, version: 0 });
  const localRetry = retryState.identity === identity ? retryState.version : 0;
  const pendingMetadataRefresh = useRef<string | null>(null);
  if (pendingMetadataRefresh.current !== identity)
    pendingMetadataRefresh.current = null;
  const [state, setState] = useState<{
    identity: string;
    result: CoverResult | undefined;
    shown: boolean;
    loading: boolean;
  }>(() => ({
    identity,
    result: cache.peek(scope, work.workId),
    shown: true,
    loading: false,
  }));
  const current =
    state.identity === identity
      ? state
      : {
          identity,
          result: cache.peek(scope, work.workId),
          shown: true,
          loading: false,
        };
  const retryCover = useCallback(() => {
    pendingMetadataRefresh.current = identity;
    cache.retryFailure(scope, work.workId);
    setState({ identity, result: undefined, shown: true, loading: true });
    setRetryState((previous) => ({
      identity,
      version: previous.identity === identity ? previous.version + 1 : 1,
    }));
  }, [cache, identity, scope.source, scope.sessionId, work.workId]);
  const canRetry =
    current.result?.status === "error" ||
    (!work.coverAvailable && !current.result && !current.loading);
  const retryGesture = useCoverRetry(canRetry ? retryCover : null);
  useEffect(() => {
    let disposed = false;
    let visible: boolean | null = null;
    let priority: CoverPriority = "visible";
    let request: CoverLease | null = null;
    let retryTimer: ReturnType<typeof setTimeout> | undefined;
    setState({
      identity,
      result: cache.peek(scope, work.workId),
      shown: true,
      loading: false,
    });
    const load = () => {
      if (disposed || !visible) return;
      if (request) return;
      const cached = cache.peek(scope, work.workId);
      if (
        !cached &&
        !work.coverAvailable &&
        !resolveMissing &&
        retryVersion === 0 &&
        localRetry === 0
      ) {
        setState({ identity, result: undefined, shown: true, loading: false });
        return;
      }
      setState({ identity, result: cached, shown: true, loading: !cached });
      const job = cache.acquire(
        scope,
        work.workId,
        () => {
          // Consume only when queued work actually starts. Later scroll/cache
          // reloads must not inherit the user's one explicit metadata refresh.
          const refresh = pendingMetadataRefresh.current === identity;
          if (refresh) pendingMetadataRefresh.current = null;
          return adapter.cover(scope, work.workId, refresh);
        },
        priority,
      );
      request = job;
      void job.promise
        .then((value) => {
          if (!disposed && visible && request === job) {
            setState({ identity, result: value, shown: true, loading: false });
            // Queue pressure is temporary, not a permanently failed cover.
            if (value.status === "deferred" && value.reason === "busy")
              retryTimer = setTimeout(load, 500);
          }
        })
        .finally(() => {
          // Keep successful URLs pinned until the image leaves the viewport.
          if (
            !disposed &&
            visible &&
            request === job &&
            cache.peek(scope, work.workId)?.status === "ready"
          )
            return;
          if (request === job) request = null;
          job.release();
        });
    };
    const updateVisibility = (nextPriority: CoverPriority | null) => {
      const next = nextPriority !== null;
      if (nextPriority) {
        priority = nextPriority;
        request?.setPriority(priority);
      }
      if (visible === next) return;
      visible = next;
      if (visible) load();
      else {
        request?.release();
        request = null;
        clearTimeout(retryTimer);
        setState((previous) => ({ ...previous, shown: false, loading: false }));
      }
    };
    const stopObserving = container.current
      ? observeCover(container.current, updateVisibility)
      : undefined;
    // Without visibility observation, avoid fetching every mounted cover.
    if (!("IntersectionObserver" in window))
      setState({
        identity,
        result: { status: "error", code: "SOURCE_UNAVAILABLE" },
        shown: false,
        loading: false,
      });
    return () => {
      disposed = true;
      request?.release();
      clearTimeout(retryTimer);
      visible = false;
      stopObserving?.();
    };
  }, [
    adapter,
    scope.source,
    scope.sessionId,
    work.workId,
    work.coverAvailable,
    retryVersion,
    localRetry,
    resolveMissing,
  ]);
  return (
    <div
      ref={container}
      className="source-cover"
      data-testid={"source-cover-" + sourceWorkKey(work)}
    >
      {current.shown && current.result?.status === "ready" ? (
        <img
          loading="eager"
          decoding="async"
          src={current.result.url}
          alt=""
          onError={() => {
            const result = current.result;
            if (result?.status !== "ready") return;
            cache.decodeFailed(scope, work.workId, result.url);
            setState({
              identity,
              result: cache.peek(scope, work.workId),
              shown: true,
              loading: false,
            });
          }}
        />
      ) : (
        <span
          style={{ overflowWrap: "anywhere" }}
          data-error-code={
            current.result?.status === "error" ? current.result.code : undefined
          }
        >
          {current.result?.status === "error"
            ? coverErrorMessage(current.result.code) +
              "（" +
              current.result.code +
              "）"
            : current.result?.status === "deferred" &&
                current.result.reason === "busy"
              ? "封面正在等待空闲请求…"
              : current.loading
                ? "正在读取封面…"
                : "封面未读取"}
        </span>
      )}
      {canRetry &&
        !retryGesture.selectionMode &&
        (retryGesture.managed ? (
          <span className="cover-retry-hint">点击封面重试</span>
        ) : (
          <button
            type="button"
            className="library-cover-retry"
            onClick={retryCover}
          >
            重试读取
          </button>
        ))}
    </div>
  );
}
