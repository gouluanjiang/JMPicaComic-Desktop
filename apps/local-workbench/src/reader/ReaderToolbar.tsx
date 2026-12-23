import { useMemo, useState } from "react";
import type { RefObject } from "react";
import type { ReaderChapter, ReaderWindowControls } from "./types.ts";

export type ReaderToolbarProps = {
  title: string;
  chapters: ReaderChapter[];
  chapterId: string;
  atEnd: boolean;
  mode: "vertical" | "single";
  count: number;
  pageIndex: number;
  zoom: number;
  notice: string;
  closing: boolean;
  downloading: boolean;
  fullscreen: boolean;
  onClose(): void;
  onModeChange(mode: "vertical" | "single"): void;
  onChapterChange(chapterId: string): void;
  onJump(pageIndex: number): void;
  pageButton: RefObject<HTMLButtonElement | null>;
  onReturnToPage(): void;
  onResetZoom(): void;
  onDownload?: () => void;
  onFullscreen(): void;
  windowControls?: ReaderWindowControls;
};

/** Keep typing local. A partial page number must never move or save progress. */
function PageNumber({
  count,
  pageIndex,
  onJump,
  pageButton,
  onReturnToPage,
  closing,
}: Pick<
  ReaderToolbarProps,
  "count" | "pageIndex" | "onJump" | "pageButton" | "onReturnToPage" | "closing"
>) {
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  if (draft === null || !count || closing)
    return (
      <button
        type="button"
        className="reader-page-number"
        ref={pageButton}
        aria-label="当前页码"
        aria-description={
          count
            ? `第 ${pageIndex + 1} 页，共 ${count} 页。按 G 跳页`
            : undefined
        }
        title="跳转到指定页（G）"
        aria-keyshortcuts="G"
        disabled={!count || closing}
        onClick={() => {
          setInvalid(false);
          setDraft(String(pageIndex + 1));
        }}
      >
        {count ? pageIndex + 1 : 0} / {count || "—"}
      </button>
    );
  return (
    <span className="reader-page-number">
      <input
        type="text"
        inputMode="numeric"
        data-reader-jump=""
        aria-label="跳转页码"
        aria-description={`可输入 1 至 ${count}，回车跳转，Esc 取消`}
        autoFocus
        aria-invalid={invalid}
        value={draft}
        onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => {
          setDraft(event.target.value);
          setInvalid(false);
        }}
        onBlur={() => setDraft(null)}
        onKeyDown={(event) => {
          if (
            event.nativeEvent.isComposing ||
            !["Enter", "Escape"].includes(event.key)
          )
            return;
          event.preventDefault();
          if (event.key === "Enter") {
            const number = draft.normalize("NFKC").trim();
            const page = Number(number);
            if (!/^\d+$/.test(number) || page < 1 || page > count) {
              setInvalid(true);
              event.currentTarget.select();
              return;
            }
            onJump(page - 1);
          }
          setDraft(null);
          onReturnToPage();
        }}
      />{" "}
      / {count}
      {invalid && <small role="alert">请输入 1 至 {count} 的整数</small>}
    </span>
  );
}

/** Controls only. The reader owns chapter, position, fullscreen and persistence. */
export function ReaderToolbar(props: ReaderToolbarProps) {
  const chapters = useMemo(
    () =>
      props.chapters.map((chapter) => (
        <option key={chapter.id} value={chapter.id}>
          {chapter.title}
        </option>
      )),
    [props.chapters],
  );
  const nextChapter = useMemo(() => {
    const index = props.chapters.findIndex(
      (chapter) => chapter.id === props.chapterId,
    );
    return index >= 0 ? props.chapters[index + 1] : undefined;
  }, [props.chapters, props.chapterId]);
  return (
    <div className="reader-toolbar-zone">
      {props.atEnd && (
        <div className="reader-chapter-end" key={props.chapterId} role="status">
          <span>{nextChapter ? "本章已到最后一页" : "本书已到最后一页"}</span>
          {nextChapter && (
            <button
              disabled={props.closing}
              onClick={() => props.onChapterChange(nextChapter.id)}
            >
              下一章
            </button>
          )}
        </div>
      )}
      <div className="reader-toolbar" role="toolbar" aria-label="阅读工具">
        <div className="reader-toolbar-title">
          <span title={props.title}>{props.title}</span>
          {props.notice && <small role="status">{props.notice}</small>}
        </div>
        <div className="reader-toolbar-controls">
          <button onClick={props.onClose} disabled={props.closing}>
            {props.closing ? "正在返回…" : "返回"}
          </button>
          <select
            aria-label="阅读模式"
            value={props.mode}
            onChange={(event) =>
              props.onModeChange(event.target.value as "vertical" | "single")
            }
          >
            <option value="vertical">纵向连续</option>
            <option value="single">单页</option>
          </select>
          <select
            aria-label="选择章节"
            value={props.chapterId}
            onChange={(event) => props.onChapterChange(event.target.value)}
          >
            {chapters}
          </select>
          <input
            aria-label="阅读进度"
            type="range"
            min={1}
            max={Math.max(1, props.count)}
            value={Math.min(props.count, props.pageIndex + 1) || 1}
            disabled={!props.count}
            onChange={(event) => props.onJump(Number(event.target.value) - 1)}
          />
          <PageNumber
            key={props.chapterId}
            count={props.count}
            pageIndex={props.pageIndex}
            onJump={props.onJump}
            closing={props.closing}
            pageButton={props.pageButton}
            onReturnToPage={props.onReturnToPage}
          />
          <button onClick={props.onResetZoom} title="Ctrl + 滚轮缩放">
            {Math.round(props.zoom * 100)}%
          </button>
          {props.onDownload && (
            <button disabled={props.downloading} onClick={props.onDownload}>
              下载这本
            </button>
          )}
          <button onClick={props.onFullscreen}>
            {props.fullscreen ? "退出全屏" : "全屏"}
          </button>
          {props.windowControls && (
            <>
              <button
                aria-label="阅读窗口置顶"
                aria-pressed={props.windowControls.pinned}
                disabled={props.windowControls.pinBusy || props.closing}
                onClick={() =>
                  props.windowControls!.onPinnedChange(
                    !props.windowControls!.pinned,
                  )
                }
              >
                {props.windowControls.pinned ? "取消置顶" : "置顶"}
              </button>
              <button
                aria-label="显示主界面"
                onClick={props.windowControls.onShowMain}
              >
                主界面
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
