// Home, top to bottom as the desktop: the greeting over your mix, Made for you, Recently played,
// your liked songs, what was added lately, your albums, artists and genres.
import { useRef, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, ListMusic, Play, RefreshCw, Shuffle } from "lucide-react";
import { href, useApp } from "../app";
import { say, wasm, words } from "../core";
import { t } from "../strings";
import { AdSlot, Art, useCover } from "../ui/common";
import { songMenu } from "../ui/menu";
import { MenuContextTrigger } from "@ui-sdk/react/menu";
import { AddButtons } from "../ui/Add";

export function Card({ id, list, index }: { id: string; list: string[]; index: number }) {
  const app = useApp();
  const s = app.library.get(id);
  if (!s) return null;
  const play = () => void app.player.playList(list, index);
  return (
    <MenuContextTrigger controller={songMenu} payload={{ id, place: "row", index, play }} render={<div className="card" />}>
      <button type="button" onClick={play}>
        <span className="card-art">
          <Art id={id} />
          <Play className="card-play" aria-hidden="true" />
        </span>
        <span className="card-title">{s.title}</span>
        <span className="card-sub">{s.credit || t.unknownArtist}</span>
      </button>
    </MenuContextTrigger>
  );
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
function Row({ title, extra, children }: { title: string; extra?: ReactNode; children: ReactNode }) {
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

function Fan({ id, i }: { id: string; i: number }) {
  const url = useCover(id);
  return <span className={`fan fan${i}`}>{url ? <img src={url} alt="" /> : <ListMusic aria-hidden="true" />}</span>;
}

export function Home() {
  const app = useApp();
  const { library, player } = app;
  const [picks, setPicks] = useState<string[] | null>(null);
  const liked = library.liked();
  const made = library.mix();
  const mix = picks && picks.every((id) => library.songs.has(id)) && picks.length === made.length ? picks : made;
  const covers = (mix.length ? mix : library.recentlyAdded()).slice(0, 4);
  const wash = useCover(covers[0]);
  const n = words.rowCards;
  const cards = (ids: string[]) => ids.slice(0, n).map((id, i) => <Card key={id} id={id} list={ids} index={i} />);
  const groups = (kind: "albums" | "artists" | "genres") => {
    let all = library.groups(kind);
    if (kind === "albums") all = all.filter((g) => g.name !== "Singles");
    if (kind !== "albums") all = [...all].sort((a, b) => b.ids.length - a.ids.length);
    return all.slice(0, n);
  };
  const albums = groups("albums"), artists = groups("artists"), genres = groups("genres");
  const empty = !library.songs.size;
  return (
    <div className="page home">
      <h1 className="sr-only">{t.home}</h1>
      <div className="hero">
        {wash && <img className="hero-wash" src={wash} alt="" />}
        <div className="hero-words">
          <p className="hero-title">{say("greeting", "", new Date().getHours())}</p>
          <p className="hero-sub">{empty ? t.heroEmpty : mix.length ? t.heroMix(mix.length) : t.heroNoMix}</p>
          <div className="buttons">
            {mix.length > 0 ? (
              <>
                <button type="button" className="btn primary" onClick={() => void player.playList(mix, 0)}><Play aria-hidden="true" />{t.playMix}</button>
                <button type="button" className="btn" onClick={() => void player.playShuffled(mix)}><Shuffle aria-hidden="true" />{t.shuffle}</button>
              </>
            ) : empty ? (
              <AddButtons />
            ) : (
              <button type="button" className="btn primary" onClick={() => void player.playShuffled(library.all())}><Shuffle aria-hidden="true" />{t.shuffle}</button>
            )}
          </div>
        </div>
        <div className="fans" aria-hidden="true">{covers.map((id, i) => <Fan key={id} id={id} i={i} />)}</div>
      </div>
      <AdSlot name="home-top" />
      {mix.length > 0 && (
        <Row title={t.madeForYou} extra={<button type="button" className="icon-btn" aria-label={t.newPicks} title={t.newPicks} onClick={() => setPicks(wasm.shuffleIds(made, library.counts(), Date.now()))}><RefreshCw aria-hidden="true" /></button>}>
          {cards(mix)}
        </Row>
      )}
      {library.recentlyPlayed().length > 0 && <Row title={t.recentlyPlayed}>{cards(library.recentlyPlayed())}</Row>}
      {liked.length > 0 && <Row title={t.yourLiked} extra={<a className="btn small" href={href("liked")}><ListMusic aria-hidden="true" />{t.seeAll}</a>}>{cards(liked)}</Row>}
      {!empty && <Row title={t.recentlyAdded}>{cards(library.recentlyAdded())}</Row>}
      <AdSlot name="home-middle" />
      {albums.length > 0 && <Row title={t.yourAlbums}>{albums.map((g) => <GroupCard key={g.name} kind="albums" {...g} />)}</Row>}
      {artists.length > 0 && <Row title={t.yourArtists}>{artists.map((g) => <GroupCard key={g.name} kind="artists" {...g} />)}</Row>}
      {genres.length > 0 && <Row title={t.yourGenres}>{genres.map((g) => <GroupCard key={g.name} kind="genres" {...g} />)}</Row>}
      {empty && <p className="dim stays">{t.stays}</p>}
    </div>
  );
}
