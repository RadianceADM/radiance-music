// Home, top to bottom as the desktop: the greeting over your mix, Made for you, Recently played,
// your liked songs, what was added lately, your albums, artists and genres.
import { lazy, Suspense, useState } from "react";
import { ListMusic, Play, Shuffle } from "lucide-react";
import { useApp } from "../app";
import { say } from "../core";
import { t } from "../strings";
import { AdSlot, Art, useCover } from "../ui/common";
import { AddButtons } from "../ui/Add";
import { Shelf } from "../free/Shelf";

function Fan({ id, i }: { id: string; i: number }) {
  const url = useCover(id);
  return <span className={`fan fan${i}`}>{url ? <img src={url} alt="" /> : <ListMusic aria-hidden="true" />}</span>;
}

const HomeRows = lazy(() => import("./HomeRows"));

export function Home() {
  const app = useApp();
  const { library, player } = app;
  const [picks, setPicks] = useState<string[] | null>(null);
  const made = library.mix();
  const mix = picks && picks.every((id) => library.songs.has(id)) && picks.length === made.length ? picks : made;
  const covers = (mix.length ? mix : library.recentlyAdded()).slice(0, 4);
  const wash = useCover(covers[0]);
  const empty = !library.count();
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
      {empty && <Shelf />}
      {!empty && (
        <Suspense>
          <HomeRows mix={mix} made={made} onPicks={setPicks} />
        </Suspense>
      )}
      {!empty && <Shelf />}
      {empty && <p className="dim stays">{t.stays}</p>}
    </div>
  );
}
