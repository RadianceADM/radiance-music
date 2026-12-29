// The page's end of the splitter's frame: made at the first split, one split at a time.

export type SplitStage = { stage: "loading" | "splitting"; done: number };

export interface SplitPort {
  /** true: split; false: cancelled. */
  split(id: string, file: File, progress: (p: SplitStage) => void): Promise<boolean>;
  cancel(): void;
}

export class FrameSplitter implements SplitPort {
  private frame: Promise<HTMLIFrameElement> | null = null;
  private heard: ((data: any) => void) | null = null;
  private stop: (() => void) | null = null;

  constructor(private url: URL) {}

  private open() {
    return (this.frame ??= new Promise((done, fail) => {
      const frame = document.createElement("iframe");
      frame.hidden = true;
      frame.title = "Splitter";
      frame.src = this.url.href;
      const gaveUp = setTimeout(() => {
        this.frame = null;
        frame.remove();
        fail(new Error("The splitter didn't open."));
      }, 30_000);
      addEventListener("message", ({ source, origin, data }) => {
        if (source !== frame.contentWindow || origin !== location.origin) return;
        if (data.type === "ready") {
          clearTimeout(gaveUp);
          done(frame);
        } else this.heard?.(data);
      });
      document.body.append(frame);
    }));
  }

  async split(id: string, file: File, progress: (p: SplitStage) => void) {
    let cancelled = false;
    this.stop = () => (cancelled = true);
    const frame = await this.open();
    if (cancelled) return false;
    return new Promise<boolean>((done, fail) => {
      this.stop = () => {
        this.heard = null;
        frame.contentWindow!.postMessage({ type: "cancel" }, location.origin);
        done(false);
      };
      this.heard = (data) => {
        if (data.key !== id) return;
        document.documentElement.dataset.splitter = data.isolated ? "isolated" : "single";
        if (data.type === "loading") progress({ stage: "loading", done: data.done });
        else if (data.type === "splitting") progress({ stage: "splitting", done: 0 });
        else if (data.type === "progress") progress({ stage: "splitting", done: data.done });
        else if (data.type === "done") done(true);
        else if (data.type === "error") fail(new Error(data.message));
      };
      frame.contentWindow!.postMessage({ type: "split", file, key: id }, location.origin);
    });
  }

  cancel() {
    this.stop?.();
  }
}
