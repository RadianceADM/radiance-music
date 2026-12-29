// The player bar (the desktop's: song at the left, controls and seek in the middle, volume, like,
// lyrics and queue at the right); on a narrow screen a mini player over the tabs.
import { useState } from "react";
import { Heart, Home, Library, ListMusic, Mic, Music2, Pause, Play, Repeat, Repeat1, Search, Shuffle, SkipBack, SkipForward, Text, Volume2, VolumeX } from "lucide-react";
import { href, useApp } from "../app";
import { clock, t } from "../strings";
import { Art, IconButton, Range, useClock, useMedia } from "./common";
import { toggleLike } from "./actions";
import { openSing } from "./openSing";
import { Licence } from "./Licence";

export function Transport() {
  const { player } = useApp();
  const has = !!player.current;
  const repeat = player.repeat;
  const Again = repeat === "one" ? Repeat1 : Repeat;
  return (
    <div className="transport">
      <IconButton label={t.shuffle} aria-pressed={player.shuffle} className={player.shuffle ? "on" : ""} onClick={() => player.setShuffle(!player.shuffle)}>
        <Shuffle aria-hidden="true" />
      </IconButton>
      <IconButton label={t.previous} disabled={!has} onClick={() => void player.skip(-1)}>
        <SkipBack aria-hidden="true" className="solid" />
      </IconButton>
      <IconButton label={player.playing ? t.pause : t.play} className="play" disabled={!has} onClick={() => void player.toggle()}>
        {player.playing ? <Pause aria-hidden="true" className="solid" /> : <Play aria-hidden="true" className="solid" />}
      </IconButton>
      <IconButton label={t.next} disabled={!has || !player.queue.canNext()} onClick={() => void player.skip(1)}>
        <SkipForward aria-hidden="true" className="solid" />
      </IconButton>
      <IconButton label={repeat === "all" ? t.repeatAll : repeat === "one" ? t.repeatOne : t.repeatOff} className={repeat === "off" ? "" : "on"} onClick={() => player.cycleRepeat()}>
        <Again aria-hidden="true" />
      </IconButton>
    </div>
  );
}

export function Seek() {
  const { player } = useApp();
  const at = useClock();
  const [held, setHeld] = useState<number | null>(null);
  const length = player.duration();
  const shown = Math.min(held ?? at, length);
  return (
    <div className="seek">
      <span className="num dim">{clock(shown)}</span>
      <Range
        label={t.seek}
        value={shown}
        max={Math.max(1, length)}
        step={1}
        disabled={!player.current}
        format={(v) => `${clock(v)} / ${clock(length)}`}
        onChange={setHeld}
        onCommit={(v) => {
          setHeld(null);
          player.seek(v);
        }}
      />
      <span className="num dim">{clock(length)}</span>
    </div>
  );
}

export function LyricsAndQueue() {
  const app = useApp();
  const open = (tab: string) => app.set(app.ui.panel && app.ui.panelTab === tab ? { panel: false } : { panel: true, panelTab: tab });
  return (
    <>
      <IconButton label={t.sing} aria-pressed={app.ui.route.page === "sing"} className={app.ui.route.page === "sing" ? "on" : ""} disabled={!app.player.current} onClick={() => openSing(app)}>
        <Mic aria-hidden="true" />
      </IconButton>
      <IconButton label={t.lyrics} aria-expanded={app.ui.panel && app.ui.panelTab === "lyrics"} onClick={() => (app.ui.route.page === "playing" && matchMedia("(min-width: 1060px)").matches ? void 0 : open("lyrics"))} disabled={app.ui.route.page === "playing" && matchMedia("(min-width: 1060px)").matches}>
        <Text aria-hidden="true" />
      </IconButton>
      <IconButton label={t.queue} aria-expanded={app.ui.panel && app.ui.panelTab === "queue"} onClick={() => open("queue")}>
        <ListMusic aria-hidden="true" />
      </IconButton>
    </>
  );
}

function NowSong() {
  const app = useApp();
  const id = app.player.current;
  const s = id ? app.library.get(id) : undefined;
  return (
    <a className="bar-song" href={href("playing")} title={t.nowPlaying}>
      <Art id={id} />
      <span className="row-words">
        <span className="row-title">{s?.title ?? t.nothingPlaying}</span>
        {s && <span className="row-sub">{app.library.isFetching(s.id) ? t.fetching : s.byline || t.unknownArtist}</span>}
      </span>
    </a>
  );
}

function Like() {
  const app = useApp();
  const id = app.player.current;
  const liked = !!(id && app.library.get(id)?.liked);
  return (
    <IconButton label={liked ? t.unlike : t.like} aria-pressed={liked} className={`heart ${liked ? "on" : ""}`} disabled={!id} onClick={() => id && toggleLike(app, id)}>
      <Heart aria-hidden="true" />
    </IconButton>
  );
}

export function PlayerBar() {
  const { player } = useApp();
  const { volume, muted } = player.settings;
  return (
    <footer className="playbar" aria-label={t.playing}>
      <div className="bar-left">
        <NowSong />
        <Licence id={player.current} />
      </div>
      <div className="bar-middle">
        <Transport />
        <Seek />
      </div>
      <div className="bar-end">
        <IconButton label={muted ? t.unmute : t.mute} aria-pressed={muted} onClick={() => player.setMuted(!muted)}>
          {muted || volume === 0 ? <VolumeX aria-hidden="true" /> : <Volume2 aria-hidden="true" />}
        </IconButton>
        <Range className="volume" label={t.volume} value={muted ? 0 : Math.round(volume * 100)} max={100} step={2} format={(v) => `${v}%`} onChange={(v) => player.setVolume(v / 100)} />
        <Like />
        <LyricsAndQueue />
      </div>
    </footer>
  );
}

export function MiniPlayer() {
  const app = useApp();
  const { player } = app;
  const roomy = useMedia("(min-width: 600px)");
  if (!player.current || app.ui.route.page === "playing") return null;
  return (
    <div className="mini" aria-label={t.playing} role="region">
      <NowSong />
      <Licence id={player.current} />
      <Like />
      {roomy && (
        <IconButton label={t.previous} onClick={() => void player.skip(-1)}>
          <SkipBack aria-hidden="true" className="solid" />
        </IconButton>
      )}
      <IconButton label={player.playing ? t.pause : t.play} className="play" onClick={() => void player.toggle()}>
        {player.playing ? <Pause aria-hidden="true" className="solid" /> : <Play aria-hidden="true" className="solid" />}
      </IconButton>
      <IconButton label={t.next} disabled={!player.queue.canNext()} onClick={() => void player.skip(1)}>
        <SkipForward aria-hidden="true" className="solid" />
      </IconButton>
      {roomy && <LyricsAndQueue />}
    </div>
  );
}

export function Tabs() {
  const app = useApp();
  const page = app.ui.route.page;
  const inLibrary = ["library", "liked", "history", "albums", "artists", "genres", "group", "playlist"].includes(page);
  return (
    <nav className="tabs" aria-label={t.tabs}>
      {(
        [
          ["home", t.home, Home, page === "home"],
          ["search", t.search, Search, page === "search"],
          ["library", t.library, Library, inLibrary],
          ["playing", t.playing, Music2, page === "playing"],
        ] as const
      ).map(([to, label, Icon, on]) => (
        <a key={to} href={href(to)} aria-current={on ? "page" : undefined}>
          <Icon aria-hidden="true" />
          <span>{label}</span>
        </a>
      ))}
    </nav>
  );
}
