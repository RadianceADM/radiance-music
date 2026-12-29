import { useContext, useEffect, useRef, useState } from "react";
import { Heart, Play, Search, Shuffle } from "lucide-react";
import { useApp } from "../app";
import { bytes, t } from "../strings";
import { AdSlot, Empty } from "../ui/common";
import { ROW, Scroller, SongList } from "../ui/SongList";

/** The A to Z rail: a letter goes to its first song; it's also the list's scroll bar. */
function Rail({ letters, jump, first }: { letters: [string, number | null][]; jump: (row: number) => void; first: string }) {
  const go = (i: number) => {
    const row = letters[i]?.[1];
    if (row !== null && row !== undefined) jump(row);
  };
  const at = (e: React.PointerEvent<HTMLElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    go(Math.floor(((e.clientY - r.top) / r.height) * letters.length));
  };
  return (
    <nav className="rail" aria-label={t.jumpTo} onPointerDown={(e) => (e.currentTarget.setPointerCapture(e.pointerId), at(e))} onPointerMove={(e) => e.buttons === 1 && at(e)}>
      {letters.map(([l, row], i) => (
        <button type="button" key={l} disabled={row === null} className={l === first ? "on" : ""} aria-current={l === first ? "true" : undefined} onClick={() => go(i)}>
          {l}
        </button>
      ))}
    </nav>
  );
}

export function Liked() {
  const app = useApp();
  const { library, player } = app;
  const [q, setQ] = useState("");
  const all = library.likedAz();
  const shown = library.search(all, q);
  const letters = library.letters(shown);
  const jump = useRef<((i: number) => void) | null>(null);
  const scroller = useContext(Scroller);
  const [first, setFirst] = useState("");
  useEffect(() => {
    if (!scroller) return;
    const seen = () => {
      const top = scroller.getBoundingClientRect().top + 8;
      const row = [...scroller.querySelectorAll<HTMLElement>('[role="listitem"]')].find((r) => r.getBoundingClientRect().bottom > top + ROW / 2);
      const n = row ? Number(row.getAttribute("aria-posinset")) - 1 : 0;
      setFirst([...letters].reverse().find(([, at]) => at !== null && at <= n)?.[0] ?? "");
    };
    seen();
    scroller.addEventListener("scroll", seen, { passive: true });
    return () => scroller.removeEventListener("scroll", seen);
  }, [scroller, app.version, q]);
  return (
    <div className="page with-rail">
      <h1>{t.liked}</h1>
      <div className="search-box">
        <Search aria-hidden="true" />
        <input type="search" className="input" aria-label={t.likedSearch} placeholder={t.likedSearch} autoComplete="off" autoCapitalize="off" spellCheck={false} enterKeyHint="search" value={q} onChange={(e) => setQ(e.target.value)} />
      </div>
      <div className="section-head">
        <p className="dim">{all.length ? t.likedCount(all.length, bytes(library.bytes())) : t.likedEmpty}</p>
        <div className="buttons">
          <button type="button" className="btn primary" disabled={!shown.length} onClick={() => void player.playList(shown, 0)}><Play aria-hidden="true" />{t.play}</button>
          <button type="button" className="btn" disabled={!shown.length} onClick={() => void player.playShuffled(shown)}><Shuffle aria-hidden="true" />{t.shuffle}</button>
        </div>
      </div>
      <AdSlot name="liked" />
      {!all.length ? (
        <Empty icon={<Heart />} title={t.likedEmpty} />
      ) : !shown.length ? (
        <Empty icon={<Search />} title={t.noMatch(q.trim())} />
      ) : (
        <>
          <SongList ids={shown} label={t.liked} apiRef={jump} />
          <Rail letters={letters} jump={(row) => jump.current?.(row)} first={first} />
        </>
      )}
    </div>
  );
}
