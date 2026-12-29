// Every free song: play, like and the whole song menu, as any song; its credit under it, and keeping
// it for offline.
import { useState } from "react";
import { CircleCheck, Download, Info, Play, Shuffle, WifiOff } from "lucide-react";
import { href, useApp } from "../app";
import { t } from "../strings";
import { toast } from "../ui/notify";
import { Licence } from "../ui/Licence";
import { SongRow } from "../ui/SongList";
import { FREE, FREE_IDS } from "./songs";

export function FreePage() {
  const app = useApp();
  const { library, player } = app;
  const [keeping, setKeeping] = useState<{ done: number; of: number } | null>(null);
  const left = FREE_IDS.filter((id) => !library.isKept(id));

  /** Fetches and keeps, one after the other; stops at the first that can't be. */
  async function keep(ids: string[]) {
    void navigator.storage.persist?.().catch(() => false);
    for (let i = 0; i < ids.length; i++) {
      if (ids.length > 1) setKeeping({ done: i, of: ids.length });
      try {
        await library.file(ids[i]);
        if (!library.isKept(ids[i])) break; // no room: said already
      } catch (e) {
        toast((e as Error).name === "QuotaExceededError" ? t.freeNoRoom : (e as Error).message);
        break;
      }
    }
    setKeeping(null);
  }

  return (
    <div className="page free">
      <h1>{t.free}</h1>
      <p className="dim">{t.freeHint}</p>
      {!app.ui.online && (
        <p className="free-offline" role="status">
          <WifiOff aria-hidden="true" />
          {t.freeOfflineNote}
        </p>
      )}
      <div className="buttons">
        <button type="button" className="btn primary" onClick={() => void player.playList(FREE_IDS, 0)}>
          <Play aria-hidden="true" />
          {t.playAll}
        </button>
        <button type="button" className="btn" onClick={() => void player.playShuffled(FREE_IDS)}>
          <Shuffle aria-hidden="true" />
          {t.shuffle}
        </button>
        <button type="button" className="btn" disabled={!left.length || keeping !== null} onClick={() => void keep(left)}>
          <Download aria-hidden="true" />
          {keeping ? t.keeping(keeping.done + 1, keeping.of) : left.length ? t.keepAll : t.keptHere}
        </button>
        <a className="btn" href={href("credits")}>
          <Info aria-hidden="true" />
          {t.credits}
        </a>
      </div>
      <ul className="free-list">
        {FREE.map((f, i) => {
          const id = f.sha256;
          return (
            <li key={id}>
              <SongRow id={id} index={i} now={id === player.current} onPlay={() => void player.playList(FREE_IDS, i)} />
              <div className="free-credit caption">
                <Licence id={id} source />
                {library.isFetching(id) ? (
                  <span className="dim free-state" role="status">
                    <span className="spinner small" aria-hidden="true" />
                    {t.fetching}
                  </span>
                ) : library.isKept(id) ? (
                  <span className="dim free-state">
                    <CircleCheck aria-hidden="true" />
                    {t.keptHere}
                  </span>
                ) : (
                  <button type="button" className="btn small" aria-label={t.keepOfflineOf(f.title)} onClick={() => void keep([id])}>
                    <Download aria-hidden="true" />
                    {t.keepOffline}
                  </button>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
