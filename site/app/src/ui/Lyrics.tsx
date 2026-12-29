// The song's words: the person's own only (its file's tags, a .lrc, or Edit Lyrics). Timed ones light
// up as they're sung, by the apps' own rule (WebLyrics); a click on a line goes there.
import { useEffect, useMemo, useRef, useState } from "react";
import { PenLine, Text } from "lucide-react";
import { useApp } from "../app";
import { wasm, words } from "../core";
import { t } from "../strings";
import { Empty } from "./common";

export function Lyrics({ id }: { id: string | null }) {
  const app = useApp();
  const text = (id && app.library.get(id)?.lyrics) || "";
  const lyrics = useMemo(() => {
    const l = new wasm.WebLyrics(text, "auto");
    return { l, lines: l.lines(), heads: l.heads(), plain: l.plain() };
  }, [text]);
  const [lit, setLit] = useState<[number, number][]>([]);
  const box = useRef<HTMLDivElement>(null);
  const live = id === app.player.current;

  useEffect(() => {
    setLit([]);
    if (!live || !lyrics.lines.length) return;
    let frame = 0;
    let was = "";
    const tick = () => {
      const now = lyrics.l.lit(app.player.position());
      if (String(now) !== was) {
        was = String(now);
        setLit(now);
      }
      frame = requestAnimationFrame(tick);
    };
    tick();
    return () => cancelAnimationFrame(frame);
  }, [lyrics, live]);

  const lead = lit[0]?.[0];
  useEffect(() => {
    const line = box.current?.querySelector<HTMLElement>(`[data-line="${lead ?? 0}"]`);
    const scroller = box.current;
    if (!line || !scroller) return;
    // (only the lyrics move, never the page)
    scroller.scrollTo({ top: line.offsetTop - scroller.clientHeight / 2 + line.offsetHeight / 2, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  }, [lead]);

  if (!lyrics.lines.length && !lyrics.plain) {
    return (
      <Empty icon={<Text />} title={id ? t.noLyrics : t.nothingPlaying}>
        {id && (
          <>
            <p className="caption dim">{t.noLyricsHint}</p>
            <button type="button" className="btn" onClick={() => app.set({ dialog: { kind: "editLyrics", id } })}>
              <PenLine aria-hidden="true" />
              {words.editLyrics}
            </button>
          </>
        )}
      </Empty>
    );
  }
  return (
    <div className="lyrics" ref={box} tabIndex={0} role="region" aria-label={t.lyrics}>
      {lyrics.plain ? (
        <p className="lyric-plain">{lyrics.plain}</p>
      ) : (
        lyrics.lines.map(([line, start], i) => {
          const on = lit.find((l) => l[0] === i);
          const chars = on ? [...line] : [];
          return (
            <button type="button" key={i} data-line={i} className={`lyric ${on ? "now" : ""}`} onClick={() => live && app.player.seek(start)}>
              <Text aria-hidden="true" />
              {lyrics.heads[i] && <span className="singer">{lyrics.heads[i]}</span>}
              {on ? (
                <>
                  <span className="sung">{chars.slice(0, on[1]).join("")}</span>
                  <span className="unsung">{chars.slice(on[1]).join("")}</span>
                </>
              ) : (
                <span>{line}</span>
              )}
            </button>
          );
        })
      )}
    </div>
  );
}
