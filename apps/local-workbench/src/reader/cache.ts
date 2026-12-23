import type { ReaderImage } from "./types.ts";
import { ReaderError } from "./runtime.ts";

export type CachedPage =
  | { state: "loading" }
  | { state: "deferred"; bytes: number }
  | { state: "error"; error: unknown }
  | { state: "ready"; image: ReaderImage };
export class ReaderPageCache {
  readonly entries = new Map<number, CachedPage>();
  private desired: number[] = [];
  private inFlight = new Set<number>();
  private disposed = false;
  private readonly load: (pageIndex: number) => Promise<ReaderImage>;
  private readonly changed: () => void;
  readonly maxBytes: number;
  constructor(
    load: (pageIndex: number) => Promise<ReaderImage>,
    changed: () => void,
    maxBytes = 96 * 1024 * 1024,
  ) {
    this.load = load;
    this.changed = changed;
    this.maxBytes = maxBytes;
  }
  get bytes(): number {
    let result = 0;
    for (const entry of this.entries.values())
      if (entry.state === "ready") result += imageBytes(entry.image);
    return result;
  }
  request(pages: number[]): void {
    if (this.disposed) return;
    const desired = [...new Set(pages)].slice(0, 12);
    this.desired = desired;
    for (const key of this.entries.keys())
      if (!this.desired.includes(key)) this.entries.delete(key);
    // Reconsider a deferred page when it becomes current or room opens up.
    let available = this.maxBytes - this.bytes;
    for (const index of desired) {
      const entry = this.entries.get(index);
      if (entry?.state !== "deferred") continue;
      if (index === desired[0] || entry.bytes <= available) {
        this.entries.delete(index);
        available -= entry.bytes;
      }
    }
    this.pump();
  }
  retry(page: number): void {
    const state = this.entries.get(page)?.state;
    if (state !== "error" && state !== "deferred") return;
    // Explicit choices take precedence even when the chapter fits on one screen.
    this.desired = [page, ...this.desired.filter((index) => index !== page)];
    this.entries.delete(page);
    this.pump();
  }
  dispose(): void {
    this.disposed = true;
    this.desired = [];
    this.entries.clear();
  }
  private pump(): void {
    if (this.disposed) return;
    for (const index of this.desired) {
      if (this.inFlight.size >= 2) return;
      if (this.inFlight.has(index) || this.entries.has(index)) continue;
      this.inFlight.add(index);
      this.entries.set(index, { state: "loading" });
      void this.load(index)
        .then((image) => {
          if (this.disposed || !this.desired.includes(index)) return;
          if (image.pageIndex !== index)
            throw new ReaderError("READER_STALE_RESPONSE");
          const size = imageBytes(image);
          if (size > this.maxBytes) throw new ReaderError("READER_IMAGE_LIMIT");
          // Reserve space for higher priorities first. Never evict errors
          // or in-flight reads, and avoid evicting anything for a page that cannot fit.
          let free = this.maxBytes;
          for (const key of this.desired) {
            const entry = this.entries.get(key);
            if (key === index) {
              if (free < size) {
                this.entries.set(index, { state: "deferred", bytes: size });
                return;
              }
              this.entries.set(index, { state: "ready", image });
              free -= size;
            } else if (entry?.state === "ready") {
              const bytes = imageBytes(entry.image);
              if (bytes <= free) free -= bytes;
              else this.entries.set(key, { state: "deferred", bytes });
            }
          }
        })
        .catch((error: unknown) => {
          if (!this.disposed && this.desired.includes(index))
            this.entries.set(index, { state: "error", error });
        })
        .finally(() => {
          this.inFlight.delete(index);
          if (!this.disposed) {
            this.changed();
            this.pump();
          }
        });
    }
  }
}
function imageBytes(image: ReaderImage): number {
  return image.dataUrl.length * 2 + image.width * image.height * 4;
}
