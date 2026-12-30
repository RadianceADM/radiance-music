// Home's rows of cards: fetched once there are songs.
import { useRef, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, ListMusic, Play, RefreshCw } from "lucide-react";
import { href, useApp } from "../app";
import { say, wasm, words } from "../core";
import { t } from "../strings";
import { AdSlot, Art } from "../ui/common";
import { useExtras } from "../ui/extras";

export function Card({ id, list, index }: { id: string; list: string[]; index: number }) {
  const app = useApp();
  const extras = useExtras(true);
  const s = app.library.get(id);
  if (!s) return null;
  const play = () => void app.player.playList(list, index);
  const button = (
      <button type="button" onClick={play}>
        <span className="card-art">
          <Art id={id} />
          <Play className="card-play" aria-hidden="true" />
        </span>
        <span className="card-title">{s.title}</span>
        <span className="card-sub">{s.credit || t.unknownArtist}</span>
      </button>
  );
  if (!extras) return <div className="card">{button}</div>;
  return <extras.menu.CardMenu payload={{ id, place: "row", index, play }}>{button}</extras.menu.CardMenu>;
}

export function GroupCard({ kind, name, ids }: { kind: string; name: string; ids: string[] }) {
  return (
    <div className="card">
      <a href={href("group", kind, name)}>
        <span className={`card-art ${kind === "genres" ? "tile" : ""}`}>
          <Art id={ids[0]} round={kind === "artists"} />
          {kind === "genres" && <span className="tile-label">{name}</span>}
        </span>
        {kind !== "genres" && <span className="card-title">{name}</span>}
        {kind !== "genres" && <span className="card-sub">{say("songs", "", ids.length)}</span>}
      </a>
    </div>
  );
}

/** A titled row of cards that scrolls sideways. */
export function Row({ title, extra, children }: { title: string; extra?: ReactNode; children: ReactNode }) {
  const strip = useRef<HTMLDivElement>(null);
  const by = (dir: number) => strip.current?.scrollBy({ left: dir * strip.current.clientWidth * 0.85, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  return (
    <section className="home-row" aria-label={title}>
      <div className="section-head">
        <h2>{title}</h2>
        {extra}
        <button type="button" className="icon-btn arrows" aria-label={`${t.scrollBack}: ${title}`} onClick={() => by(-1)}>
          <ChevronLeft aria-hidden="true" />
        </button>
        <button type="button" className="icon-btn arrows" aria-label={`${t.scrollMore}: ${title}`} onClick={() => by(1)}>
          <ChevronRight aria-hidden="true" />
        </button>
      </div>
      <div className="strip" ref={strip}>{children}</div>
    </section>
  );
}

export default function HomeRows({ mix, made, onPicks }: { mix: string[]; made: string[]; onPicks: (ids: string[]) => void }) {
  const app = useApp();
  const { library } = app;
  const n = words.rowCards;
  const cards = (ids: string[]) => ids.slice(0, n).map((id, i) => <Card key={id} id={id} list={ids} index={i} />);
  const groups = (kind: "albums" | "artists" | "genres") => {
    let all = library.groups(kind);
    if (kind === "albums") all = all.filter((g) => g.name !== "Singles");
    if (kind !== "albums") all = [...all].sort((a, b) => b.ids.length - a.ids.length);
    return all.slice(0, n);
  };
  const albums = groups("albums"), artists = groups("artists"), genres = groups("genres");
  const liked = library.liked();
  return (
    <>
      {mix.length > 0 && (
        <Row title={t.madeForYou} extra={<button type="button" className="icon-btn" aria-label={t.newPicks} title={t.newPicks} onClick={() => onPicks(wasm.shuffleIds(made, library.counts(), Date.now()))}><RefreshCw aria-hidden="true" /></button>}>
          {cards(mix)}
        </Row>
      )}
      {library.recentlyPlayed().length > 0 && <Row title={t.recentlyPlayed}>{cards(library.recentlyPlayed())}</Row>}
      {liked.length > 0 && <Row title={t.yourLiked} extra={<a className="btn small" href={href("liked")}><ListMusic aria-hidden="true" />{t.seeAll}</a>}>{cards(liked)}</Row>}
      {<Row title={t.recentlyAdded}>{cards(library.recentlyAdded())}</Row>}
      <AdSlot name="home-middle" />
      {albums.length > 0 && <Row title={t.yourAlbums}>{albums.map((g) => <GroupCard key={g.name} kind="albums" {...g} />)}</Row>}
      {artists.length > 0 && <Row title={t.yourArtists}>{artists.map((g) => <GroupCard key={g.name} kind="artists" {...g} />)}</Row>}
      {genres.length > 0 && <Row title={t.yourGenres}>{genres.map((g) => <GroupCard key={g.name} kind="genres" {...g} />)}</Row>}
    </>
  );
}
