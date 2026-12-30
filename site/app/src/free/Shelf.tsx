// Home's shelf of free songs: light (no menus, no lists), so the first visit stays small.
import { Gift, Play } from "lucide-react";
import { href, useApp } from "../app";
import { t } from "../strings";
import { Licence } from "../ui/Licence";
import { coverPath } from "./cover";
import { FREE, FREE_IDS } from "./songs";

const SHOWN = 8;

export function Shelf() {
  const app = useApp();
  return (
    <section className="home-row free-shelf" aria-label={t.free}>
      <div className="section-head">
        <h2>{t.free}</h2>
        <a className="btn small" href={href("free")}>
          <Gift aria-hidden="true" />
          {t.freeAll(FREE.length)}
        </a>
      </div>
      {!app.library.count() && <p className="dim caption">{t.freeShelfHint}</p>}
      <div className="strip">
        {FREE.slice(0, SHOWN).map((f, i) => (
          <div className="card" key={f.sha256}>
            <button type="button" onClick={() => void app.player.playList(FREE_IDS, i)}>
              <span className={`card-art free-art free-art${i % 4}`}>
                <img src={coverPath(f.album)} alt="" width="512" height="512" loading="lazy" decoding="async" />
                <Play className="card-play" aria-hidden="true" />
              </span>
              <span className="card-title">{f.title}</span>
              <span className="card-sub">{f.artist}</span>
            </button>
            <Licence id={f.sha256} />
          </div>
        ))}
      </div>
    </section>
  );
}
