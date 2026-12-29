// Rows of songs, drawn only where they're on screen (smooth at thousands), in the page's one scroller.
import { useContext, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { MenuContextTrigger } from "@ui-sdk/react/menu";
import { Ellipsis, GripVertical, Heart, Play, Scissors, X } from "lucide-react";
import { useApp } from "../app";
import { say } from "../core";
import { clock, t } from "../strings";
import { Art } from "./common";
import { toggleLike } from "./actions";
import { songMenu } from "./menu";
import { Licence } from "./Licence";
import { Scroller } from "./scroller";

export { Scroller };

/** Where a list starts inside its scroller, kept right as things above it change. */
function useStart(scroller: HTMLElement | null) {
  const ref = useRef<HTMLDivElement>(null);
  const [start, setStart] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !scroller) return;
    const measure = () => setStart(Math.round(el.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop));
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(scroller.firstElementChild ?? scroller);
    return () => watch.disconnect();
  });
  return { ref, start };
}

export function Virtual({ count, size, render, label, apiRef }: { count: number; size: number | ((i: number) => number); render: (i: number) => ReactNode; label: string; apiRef?: React.RefObject<((i: number) => void) | null> }) {
  const scroller = useContext(Scroller);
  const { ref, start } = useStart(scroller);
  const list = useVirtualizer({ count, getScrollElement: () => scroller, estimateSize: typeof size === "number" ? () => size : size, overscan: 8, scrollMargin: start });
  if (apiRef) apiRef.current = (i) => list.scrollToIndex(i, { align: "start" });
  return (
    <div ref={ref} role="list" aria-label={label} style={{ height: list.getTotalSize(), position: "relative" }}>
      {list.getVirtualItems().map((v) => (
        <div key={v.key} role="listitem" aria-setsize={count} aria-posinset={v.index + 1} style={{ position: "absolute", insetInline: 0, top: 0, height: v.size, transform: `translateY(${v.start - start}px)` }}>
          {render(v.index)}
        </div>
      ))}
    </div>
  );
}

export interface RowProps {
  id: string;
  index: number;
  place?: string;
  onPlay: () => void;
  /** Rows that can be dragged: from `index` to before the one returned. */
  onMove?: (from: number, to: number) => void;
  onRemove?: () => void;
  now?: boolean;
  side?: boolean;
  time?: string;
}

export function SongRow({ id, index, place = "row", onPlay, onMove, onRemove, now, side, time }: RowProps) {
  const app = useApp();
  const [over, setOver] = useState<"above" | "below" | null>(null);
  const s = app.library.get(id);
  if (!s) return null;
  const at = { id, place, index, play: onPlay };
  const split = app.player.split.has(id);
  const splitting = app.player.splitQueue.place(id);
  const liked = !!s.liked;
  const half = (e: React.DragEvent) => (e.clientY > e.currentTarget.getBoundingClientRect().top + e.currentTarget.clientHeight / 2 ? "below" : "above");
  return (
    <MenuContextTrigger
      controller={songMenu}
      payload={at}
      render={
        <div
          className={`row ${now ? "now" : ""} ${side ? "side" : ""} ${over ? `drop-${over}` : ""}`}
          draggable={!!onMove}
          onDragStart={(e) => e.dataTransfer.setData("text/x-row", String(index))}
          onDragOver={(e) => {
            if (!onMove || !e.dataTransfer.types.includes("text/x-row")) return;
            e.preventDefault();
            setOver(half(e));
          }}
          onDragLeave={() => setOver(null)}
          onDrop={(e) => {
            setOver(null);
            const from = e.dataTransfer.getData("text/x-row");
            if (!onMove || from === "") return;
            e.preventDefault();
            e.stopPropagation();
            onMove(Number(from), index + (half(e) === "below" ? 1 : 0));
          }}
        />
      }
    >
      {onMove && (
        <button
          type="button"
          className="icon-btn grip"
          aria-label={t.drag(s.title)}
          data-grip={id}
          onKeyDown={(e) => {
            if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
            e.preventDefault();
            onMove(index, e.key === "ArrowUp" ? index - 1 : index + 2);
            setTimeout(() => document.querySelector<HTMLElement>(`[data-grip="${id}"]`)?.focus(), 50);
          }}
        >
          <GripVertical aria-hidden="true" />
        </button>
      )}
      <button type="button" className="row-main" onClick={onPlay} aria-current={now ? "true" : undefined}>
        <span className="row-art">
          <Art id={id} />
          <Play className="row-play" aria-hidden="true" />
        </span>
        <span className="row-words">
          <span className="row-title">{s.title}</span>
          <span className="row-sub">{app.library.isFetching(id) ? t.fetching : now ? t.nowPlayingRow(s.byline) : s.byline || t.unknownArtist}</span>
        </span>
      </button>
      {!side && (
        <span className="row-marks">
          {splitting !== undefined ? <span className="spinner small" role="img" aria-label={splitting === 0 ? t.splitTip : say("splitPlace", "", splitting)} /> : split && <Scissors className="split-mark" role="img" aria-label={t.splitMark} />}
          {s.free && app.ui.route.page !== "free" && <Licence id={id} />}
          {s.format && !s.free && <span className={`pill ${s.format === "FLAC" || s.format === "WAV" ? "lossless" : ""}`}>{s.format}</span>}
          {s.plays > 0 && <span className="dim num" title={say("counts", "", s.plays, s.skips)}>{s.plays}×</span>}
        </span>
      )}
      <span className="dim num">{time ?? clock(s.seconds)}</span>
      {!side && (
        <button type="button" className={`icon-btn heart ${liked ? "on" : ""}`} aria-pressed={liked} aria-label={`${t.like}: ${s.title}`} title={liked ? t.unlike : t.like} onClick={() => toggleLike(app, id)}>
          <Heart aria-hidden="true" />
        </button>
      )}
      {onRemove && (
        <button type="button" className="icon-btn" aria-label={t.removeFrom(s.title)} title={t.remove} onClick={onRemove}>
          <X aria-hidden="true" />
        </button>
      )}
      <button type="button" className="icon-btn more" aria-label={t.moreFor(s.title)} title={t.more} aria-haspopup="menu" onClick={(e) => void songMenu.open({ payload: at, anchor: e.currentTarget })}>
        <Ellipsis aria-hidden="true" />
      </button>
    </MenuContextTrigger>
  );
}

export const ROW = 64;

/** A list that plays on from the song picked. */
export function SongList({ ids, label = t.songList, apiRef }: { ids: string[]; label?: string; apiRef?: React.RefObject<((i: number) => void) | null> }) {
  const app = useApp();
  return <Virtual label={label} apiRef={apiRef} count={ids.length} size={ROW} render={(i) => <SongRow id={ids[i]} index={i} now={ids[i] === app.player.current} onPlay={() => void app.player.playList(ids, i)} />} />;
}
