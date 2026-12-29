// Now Playing: the art (title and byline on it) and the lyrics, over the art's own colours, slowly
// drifting. On a narrow screen: the controls and the Mixer here too. No ads, ever.
import { useEffect, useRef, useState } from "react";
import { Maximize2, Minimize2, Music2 } from "lucide-react";
import { useApp } from "../app";
import { say } from "../core";
import { t } from "../strings";
import { Empty, IconButton, useCover, useMedia } from "../ui/common";
import { Lyrics } from "../ui/Lyrics";
import { Mixer, SplitProgress } from "../ui/Mixer";
import { LyricsAndQueue, Seek, Transport } from "../ui/PlayerBar";
import { toggleLike } from "../ui/menu";
import { Heart } from "lucide-react";
import { AddButtons } from "../ui/Add";

export function fullScreen(el = document.querySelector<HTMLElement>(".np")) {
  if (document.fullscreenElement) void document.exitFullscreen();
  else void el?.requestFullscreen?.().catch(() => {});
}

export function NowPlaying() {
  const app = useApp();
  const { player, library } = app;
  const id = player.current;
  const s = id ? library.get(id) : undefined;
  const cover = useCover(id, false);
  const narrow = useMedia("(max-width: 899px)");
  const [full, setFull] = useState(false);
  const page = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const heard = () => setFull(!!document.fullscreenElement);
    document.addEventListener("fullscreenchange", heard);
    return () => document.removeEventListener("fullscreenchange", heard);
  }, []);
  return (
    <div className={`np ${full ? "full" : ""}`} ref={page}>
      <h1 className="sr-only">{t.nowPlaying}</h1>
      <div className="np-backdrop" aria-hidden="true">{cover && <><img src={cover} alt="" /><img src={cover} alt="" /></>}</div>
      {!s ? (
        <Empty icon={<Music2 />} title={t.nothingPlaying}>
          <p className="caption">{t.nothingPlayingHint}</p>
          {!library.songs.size && <AddButtons />}
        </Empty>
      ) : (
        <div className="np-body">
          <div className="np-left">
            <div className="np-art" onDoubleClick={() => fullScreen(page.current)}>
              {cover ? <img src={cover} alt="" /> : <Music2 className="np-note" aria-hidden="true" />}
              <div className="np-caption">
                <h2>{s.title}</h2>
                <p>{s.byline || t.unknownArtist}</p>
                {s.plays > 0 && <p>{say("counts", "", s.plays, s.skips)}</p>}
                {s.format && <span className={`pill ${s.format === "FLAC" || s.format === "WAV" ? "lossless" : ""}`}>{s.format}</span>}
              </div>
              <div className="np-art-buttons">
                <IconButton label={full ? t.exitFullScreen : t.fullScreen} onClick={() => fullScreen(page.current)}>
                  {full ? <Minimize2 aria-hidden="true" /> : <Maximize2 aria-hidden="true" />}
                </IconButton>
              </div>
            </div>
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
