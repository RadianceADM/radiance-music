// Albums, Artists and Genres as grids, a group's own page, and History by day.
import { useContext, useLayoutEffect, useState } from "react";
import { ChevronLeft, Clock, Disc3, LayoutGrid, Play, Shuffle, User } from "lucide-react";
import { href, useApp } from "../app";
import { say, words } from "../core";
import { t } from "../strings";
import { AdSlot, Art, Empty } from "../ui/common";
import { ROW, Scroller, SongList, SongRow, Virtual } from "../ui/SongList";
import { GroupCard } from "./HomeRows";

export type Kind = "albums" | "artists" | "genres";

/** How many cards of `min` px fit across. */
function useColumns(el: HTMLElement | null, min: number) {
  const [columns, set] = useState(4);
  const [width, setWidth] = useState(800);
  useLayoutEffect(() => {
    if (!el) return;
    const watch = new ResizeObserver(() => {
      setWidth(el.clientWidth);
      set(Math.max(2, Math.floor((el.clientWidth + 12) / (min + 12))));
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, [el, min]);
  return { columns, width };
}

export function Grid({ kind }: { kind: Kind }) {
  const app = useApp();
  const [el, setEl] = useState<HTMLDivElement | null>(null);
  const { columns, width } = useColumns(el, width0(el));
  const groups = app.library.groups(kind);
  const card = (width - (columns - 1) * 12) / columns;
  const size = kind === "genres" ? card * 0.62 + 16 : card + 60;
  const Icon = kind === "albums" ? Disc3 : kind === "artists" ? User : LayoutGrid;
  return (
    <div className="page">
      <h1>{t[kind]}</h1>
      <AdSlot name={kind} />
      <div ref={setEl}>
        {!groups.length ? (
          <Empty icon={<Icon />} title={kind === "albums" ? t.albumsEmpty : kind === "artists" ? t.artistsEmpty : t.genresEmpty} />
        ) : (
          <Virtual
            key={`${columns}:${Math.round(width)}`}
            label={t[kind]}
            count={Math.ceil(groups.length / columns)}
            size={size}
            render={(row) => (
              <div className="grid-row" style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}>
                {groups.slice(row * columns, (row + 1) * columns).map((g) => <GroupCard key={g.name} kind={kind} {...g} />)}
              </div>
            )}
          />
        )}
      </div>
    </div>
  );
}

const width0 = (el: HTMLElement | null) => ((el?.clientWidth ?? 800) < 560 ? 136 : 180);

export function Group({ kind, name }: { kind: Kind; name: string }) {
  const app = useApp();
  const { library, player } = app;
  const group = library.groups(kind).find((g) => g.name === name);
  let ids = group?.ids ?? [];
  // an album in its own order
  if (kind === "albums") ids = [...ids].sort((a, b) => library.get(a)!.track - library.get(b)!.track);
  const songs = say("songs", "", ids.length);
  return (
    <div className="page">
      <a className="btn small back" href={href(kind)}><ChevronLeft aria-hidden="true" />{t[kind]}</a>
      {!group ? (
        <>
          <h1>{name}</h1>
          <Empty icon={<Disc3 />} title={t.groupGone} />
        </>
      ) : (
        <>
          <div className="group-head">
            <Art id={ids[0]} size={220} round={kind === "artists"} />
            <div>
              <h1>{name}</h1>
              <p className="dim">{kind === "albums" ? `${library.get(ids[0])?.credit} · ${songs}` : songs}</p>
              <div className="buttons">
                <button type="button" className="btn primary" onClick={() => void player.playList(ids, 0)}><Play aria-hidden="true" />{t.play}</button>
                <button type="button" className="btn" onClick={() => void player.playShuffled(ids)}><Shuffle aria-hidden="true" />{t.shuffle}</button>
              </div>
            </div>
          </div>
          <AdSlot name="group" />
          <SongList ids={ids} label={name} />
        </>
      )}
    </div>
  );
}

export function History() {
  const app = useApp();
  const { library, player } = app;
  useContext(Scroller);
  const plays = library.history.slice(0, words.historyRows).filter((p) => library.songs.has(p.song));
  const all = plays.map((p) => p.song);
  const midnight = (at: number) => new Date(at).setHours(0, 0, 0, 0);
  const now = Date.now();
  const rows: ({ day: string } | { id: string; index: number; time: string })[] = [];
  let last = "";
  plays.forEach((p, index) => {
    const date = new Date(p.at);
    const days = Math.round((midnight(now) - midnight(p.at)) / 86_400_000);
    const day = say("dayLabel", `${date.toLocaleDateString("en", { weekday: "long" })}|${date.toLocaleDateString("en", { weekday: "long", month: "long", day: "numeric", year: "numeric" })}`, days, Math.floor((now - p.at) / 3_600_000));
    if (day !== last) rows.push({ day: (last = day) });
    rows.push({ id: p.song, index, time: date.toLocaleTimeString("en", { hour: "numeric", minute: "2-digit" }) });
  });
  return (
    <div className="page">
      <h1>{t.history}</h1>
      <AdSlot name="history" />
      {!rows.length ? (
        <Empty icon={<Clock />} title={words.historyEmpty} />
      ) : (
        <Virtual
          label={t.history}
          count={rows.length}
          size={(i) => ("day" in rows[i] ? 48 : ROW)}
          render={(i) => {
            const r = rows[i];
            return "day" in r ? <h2 className="day">{r.day}</h2> : <SongRow id={r.id} index={r.index} place="history" time={r.time} onPlay={() => void player.playList(all, r.index)} />;
          }}
        />
      )}
    </div>
  );
}
