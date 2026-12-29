// The window: sidebar | page (+ the side panel), the player bar below; on a narrow screen the page,
// a mini player and tabs.
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { Clock, Disc3, Gift, Heart, Home, LayoutGrid, ListMusic, ListPlus, Menu as MenuIcon, Music2, Plus, Search, User, WifiOff } from "lucide-react";
import { href, useApp } from "../app";
import { say } from "../core";
import { t } from "../strings";
import type { Kind } from "../pages/Collections";
import { Home as HomePage } from "../pages/Home";
import { fullScreen } from "../pages/fullScreen";
import { AddInputs, pickFiles } from "./Add";
import { IconButton, useMedia } from "./common";
import { newPlaylist } from "./actions";
import { Mixer } from "./Mixer";
import { MiniPlayer, PlayerBar, Tabs } from "./PlayerBar";
import { Scroller } from "./scroller";

// fetched when first needed (the first visit stays small); the service worker has them offline
const Dialogs = lazy(() => import("./Dialogs").then((m) => ({ default: m.Dialogs })));
// the other pages and the song menu: with the first song, so they open at once
const pages = {
  collections: () => import("../pages/Collections"),
  liked: () => import("../pages/Liked"),
  playing: () => import("../pages/NowPlaying"),
  playlists: () => import("../pages/Playlists"),
  search: () => import("../pages/Search"),
  menu: () => import("./menu"),
  free: () => import("../free/FreePage"),
  credits: () => import("../free/Credits"),
};
const Grid = lazy(() => pages.collections().then((m) => ({ default: m.Grid })));
const Group = lazy(() => pages.collections().then((m) => ({ default: m.Group })));
const History = lazy(() => pages.collections().then((m) => ({ default: m.History })));
const Liked = lazy(() => pages.liked().then((m) => ({ default: m.Liked })));
const NowPlaying = lazy(() => pages.playing().then((m) => ({ default: m.NowPlaying })));
const Playlist = lazy(() => pages.playlists().then((m) => ({ default: m.Playlist })));
const LibraryHub = lazy(() => pages.playlists().then((m) => ({ default: m.LibraryHub })));
const SearchPage = lazy(() => pages.search().then((m) => ({ default: m.Search })));
const SongMenu = lazy(() => pages.menu().then((m) => ({ default: m.SongMenu })));
const FreePage = lazy(() => pages.free().then((m) => ({ default: m.FreePage })));
const Credits = lazy(() => pages.credits().then((m) => ({ default: m.Credits })));
const SingPage = lazy(() => import("../sing/SingPage"));
const SidePanel = lazy(() => import("./SidePanel").then((m) => ({ default: m.SidePanel })));

function Sidebar() {
  const app = useApp();
  const { page, a } = app.ui.route;
  const at = page === "group" ? a : page;
  const link = (to: string, label: string, Icon: typeof Home, current = at === to) => (
    <a key={to} href={"#/" + to} aria-current={current ? "page" : undefined}>
      <Icon aria-hidden="true" />
      <span>{label}</span>
    </a>
  );
  return (
    <div className="sidebar">
      <div className="brand">
        <img src="./icon.svg" alt="" width="22" height="22" />
        <span>{t.app}</span>
      </div>
      <nav aria-label={t.sidebar}>
        {link("home", t.home, Home)}
        {link("search", t.search, Search)}
        {link("playing", t.nowPlaying, Music2)}
        {link("free", t.free, Gift)}
        <p className="nav-section">{t.library}</p>
        {link("liked", t.liked, Heart)}
        {link("history", t.history, Clock)}
        {link("albums", t.albums, Disc3)}
        {link("artists", t.artists, User)}
        {link("genres", t.genres, LayoutGrid)}
        <p className="nav-section">{t.playlists}</p>
        {app.library.playlists.map((p) => (
          <a key={p.id} href={href("playlist", p.id)} title={say("playlistTip", p.name, p.songs.length)} aria-current={page === "playlist" && a === String(p.id) ? "page" : undefined}>
            <ListMusic aria-hidden="true" />
            <span>{p.name}</span>
          </a>
        ))}
        <button type="button" onClick={() => newPlaylist(app)}>
          <ListPlus aria-hidden="true" />
          <span>{t.newPlaylist}</span>
        </button>
      </nav>
      <Mixer />
    </div>
  );
}

const loadMenu = () => import("./MainMenu");
const MainMenuSdk = lazy(loadMenu);

/** The main menu: its code with the first click (or once there are songs). */
function MainMenu() {
  const app = useApp();
  const [asked, setAsked] = useState(false);
  const plain = (
    <button type="button" className="icon-btn" aria-label={t.menu} title={t.menu} aria-haspopup="menu" aria-expanded={false} onClick={() => setAsked(true)}>
      <MenuIcon aria-hidden="true" />
    </button>
  );
  if (!asked && !app.library.count()) return plain;
  return (
    <Suspense fallback={plain}>
      <MainMenuSdk open={asked} />
    </Suspense>
  );
}

function Page() {
  const app = useApp();
  const { page, a, b } = app.ui.route;
  if (page === "search") return <SearchPage />;
  if (page === "playing") return <NowPlaying />;
  if (page === "sing") return <SingPage />;
  if (page === "liked") return <Liked />;
  if (page === "history") return <History />;
  if (page === "albums" || page === "artists" || page === "genres") return <Grid key={page} kind={page} />;
  if (page === "group") return <Group kind={a as Kind} name={b} />;
  if (page === "playlist") return <Playlist id={Number(a)} />;
  if (page === "library") return <LibraryHub />;
  if (page === "free") return <FreePage />;
  if (page === "credits") return <Credits />;
  return <HomePage />;
}

/** The desktop's keys: Ctrl+F searches, F11 is full screen (Esc leaves it, the browser's own). */
function useKeys() {
  const app = useApp();
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        app.go("search");
        setTimeout(() => document.getElementById("search")?.focus(), 50);
      } else if (e.key === "F11" && app.ui.route.page === "playing") {
        e.preventDefault();
        fullScreen();
      }
    };
    addEventListener("keydown", down);
    return () => removeEventListener("keydown", down);
  }, []);
}

/** Full screen, as the desktop's: the player bar shows while the pointer moves, gone after 3 s still. */
function useIdle(on: boolean) {
  const [idle, setIdle] = useState(false);
  useEffect(() => {
    if (!on) return setIdle(false);
    let timer = 0;
    const moved = () => {
      setIdle(false);
      clearTimeout(timer);
      timer = window.setTimeout(() => setIdle(true), 3000);
    };
    moved();
    const events = ["pointermove", "pointerdown", "keydown", "focusin"];
    for (const e of events) addEventListener(e, moved);
    return () => {
      clearTimeout(timer);
      for (const e of events) removeEventListener(e, moved);
    };
  }, [on]);
  return idle;
}

/** Media keys and the lock screen. */
function useMediaSession() {
  const app = useApp();
  const { player, library } = app;
  const id = player.current;
  const s = id ? library.get(id) : undefined;
  useEffect(() => {
    const session = navigator.mediaSession;
    if (!session) return;
    const acts: [MediaSessionAction, MediaSessionActionHandler][] = [
      ["play", () => void player.play()],
      ["pause", () => player.pause()],
      ["previoustrack", () => void player.skip(-1)],
      ["nexttrack", () => void player.skip(1)],
      ["seekbackward", (d) => player.seek(Math.max(0, player.position() - (d.seekOffset ?? 10)))],
      ["seekforward", (d) => player.seek(Math.min(player.duration(), player.position() + (d.seekOffset ?? 10)))],
      ["seekto", (d) => d.seekTime !== undefined && player.seek(d.seekTime)],
    ];
    for (const [a, f] of acts) {
      try {
        session.setActionHandler(a, f);
      } catch {}
    }
  }, []);
  useEffect(() => {
    if (!navigator.mediaSession) return;
    if (!s) {
      navigator.mediaSession.metadata = null;
      return;
    }
    let url = "";
    let gone = false;
    const show = () => {
      if (!gone) navigator.mediaSession.metadata = new MediaMetadata({ title: s.title, artist: s.credit, album: s.album, artwork: url ? [{ src: url }] : [] });
    };
    show();
    if (s.cover) void library.cover(s.id, false).then((blob) => blob && ((url = URL.createObjectURL(blob)), show()));
    return () => {
      gone = true;
      URL.revokeObjectURL(url);
    };
  }, [id, s?.title]);
  useEffect(() => {
    if (!navigator.mediaSession) return;
    navigator.mediaSession.playbackState = !id ? "none" : player.playing ? "playing" : "paused";
    const duration = player.duration();
    if (duration > 0) {
      try {
        navigator.mediaSession.setPositionState({ duration, position: Math.min(duration, player.position()), playbackRate: 1 });
      } catch {}
    }
    document.title = player.playing && s ? `${s.title} · ${s.credit || t.app}` : t.app;
  });
}

export function Shell() {
  const app = useApp();
  const wide = useMedia("(min-width: 900px)");
  const [main, setMain] = useState<HTMLElement | null>(null);
  const { page, a, b } = app.ui.route;
  const panelUsed = useRef(false);
  panelUsed.current ||= app.ui.panel;
  useKeys();
  const hasSongs = app.library.count() > 0;
  useEffect(() => {
    if (hasSongs) for (const load of Object.values(pages)) void load();
  }, [hasSongs]);
  useMediaSession();
  const full = app.ui.full;
  const idle = useIdle(full);
  useEffect(() => {
    main?.scrollTo(0, 0);
    if (!matchMedia("(min-width: 1300px)").matches) app.set({ panel: false });
  }, [page, a, b]);
  useEffect(() => {
    document.documentElement.dataset.look = app.ui.look;
  }, [app.ui.look]);
  return (
    <div className={`shell ${wide ? "wide" : "narrow"} ${full ? "full" : ""} ${idle ? "idle" : ""}`}>
      <a className="skip" href="#main" onClick={(e) => (e.preventDefault(), main?.focus())}>{t.skipTo}</a>
      <div className="columns">
        {wide && <Sidebar />}
        <div className="inset">
          <header className="topbar">
            {!wide && (
              <span className="brand">
                <img src="./icon.svg" alt="" width="22" height="22" />
                <span>{t.app}</span>
              </span>
            )}
            <span className="grow" />
            {!app.ui.online && (
              <span className="offline" role="status" title={t.offlineNote}>
                <WifiOff aria-hidden="true" />
                {t.offline}
              </span>
            )}
            <IconButton label={t.addSongs} onClick={pickFiles}>
              <Plus aria-hidden="true" />
            </IconButton>
            <MainMenu />
          </header>
          <div className="stage">
            <main id="main" ref={setMain} tabIndex={-1} className={page === "playing" || page === "sing" ? page : ""}>
              <Scroller.Provider value={main}>
                <div>
                  <Suspense>
                    <Page />
                  </Suspense>
                </div>
              </Scroller.Provider>
            </main>
            {panelUsed.current && (
              <Suspense>
                <SidePanel />
              </Suspense>
            )}
          </div>
        </div>
      </div>
      {wide ? (
        <PlayerBar />
      ) : (
        <>
          <MiniPlayer />
          <Tabs />
        </>
      )}
      <AddInputs />
      {(hasSongs || page === "free") && (
        <Suspense>
          <SongMenu />
        </Suspense>
      )}
      {app.ui.dialog && (
        <Suspense>
          <Dialogs />
        </Suspense>
      )}
    </div>
  );
}
