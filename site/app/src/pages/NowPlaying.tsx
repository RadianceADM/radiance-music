// Now Playing: the art (title and byline on it) and the lyrics, over the art's own colours, slowly
// drifting. On a narrow screen: the controls and the Mixer here too. No ads, ever.
import { Maximize2, Minimize2, Music2 } from "lucide-react";
import { useApp } from "../app";
import { fullScreen } from "./fullScreen";
import { say } from "../core";
import { t } from "../strings";
import { Empty, IconButton, useCover, useMedia } from "../ui/common";
import { Lyrics } from "../ui/Lyrics";
import { Mixer, SplitProgress } from "../ui/Mixer";
import { LyricsAndQueue, Seek, Transport } from "../ui/PlayerBar";
import { toggleLike } from "../ui/actions";
import { Heart } from "lucide-react";
import { AddButtons } from "../ui/Add";
import { Licence } from "../ui/Licence";
import { freeSong } from "../free/songs";

export function NowPlaying() {
  const app = useApp();
  const { player, library } = app;
  const id = player.current;
  const s = id ? library.get(id) : undefined;
  const cover = useCover(id, false);
  const narrow = useMedia("(max-width: 899px)");
  const { full } = app.ui;
  return (
    <div className={`np ${full ? "full" : ""}`}>
      <h1 className="sr-only">{t.nowPlaying}</h1>
      <div className="np-backdrop" aria-hidden="true">{cover && <><img src={cover} alt="" /><img src={cover} alt="" /></>}</div>
      {!s ? (
        <Empty icon={<Music2 />} title={t.nothingPlaying}>
          <p className="caption">{t.nothingPlayingHint}</p>
          {!library.count() && <AddButtons />}
        </Empty>
      ) : (
        <div className="np-body">
          <div className="np-left">
            <div className="np-art" onDoubleClick={fullScreen}>
              {cover ? <img src={cover} alt="" /> : <Music2 className="np-note" aria-hidden="true" />}
              <div className="np-caption">
                <h2>{s.title}</h2>
                <p>{s.byline || t.unknownArtist}</p>
                {s.plays > 0 && <p>{say("counts", "", s.plays, s.skips)}</p>}
                {s.format && <span className={`pill ${s.format === "FLAC" || s.format === "WAV" ? "lossless" : ""}`}>{s.format}</span>}
              </div>
              <div className="np-art-buttons">
                <IconButton label={full ? t.exitFullScreen : t.fullScreen} onClick={fullScreen}>
                  {full ? <Minimize2 aria-hidden="true" /> : <Maximize2 aria-hidden="true" />}
                </IconButton>
              </div>
            </div>
            {freeSong(id) && (
              <p className="np-credit caption">
                <span>“{s.title}” {t.by(s.artist)}</span>
                <Licence id={id} source />
              </p>
            )}
            {narrow && (
              <>
                <Seek />
                <Transport />
                <div className="np-extra">
                  <IconButton label={s.liked ? t.unlike : t.like} aria-pressed={!!s.liked} className={`heart ${s.liked ? "on" : ""}`} onClick={() => toggleLike(app, s.id)}>
                    <Heart aria-hidden="true" />
                  </IconButton>
                  <LyricsAndQueue />
                </div>
                <Mixer />
              </>
            )}
            {!narrow && player.splitQueue.now() === id && <SplitProgress />}
          </div>
          <div className="np-right"><Lyrics id={id} /></div>
        </div>
      )}
    </div>
  );
}
