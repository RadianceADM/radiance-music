// The window: sidebar | page (+ the side panel), the player bar below; on a narrow screen the page,
// a mini player and tabs.
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { ToastRegion, Toast, ToastClose, ToastDescription, ToastTitle } from "@ui-sdk/react/toast";
import { Check, Circle, Clock, Disc3, FolderPlus, HardDrive, Heart, Home, Info, Keyboard, LayoutGrid, ListMusic, ListPlus, Menu as MenuIcon, Mic, MicVocal, Music2, Plus, Search, User, WifiOff, X } from "lucide-react";
import { href, useApp } from "../app";
import { say } from "../core";
import { t } from "../strings";
import { Grid, Group, History, type Kind } from "../pages/Collections";
import { Home as HomePage } from "../pages/Home";
import { Liked } from "../pages/Liked";
import { fullScreen, NowPlaying } from "../pages/NowPlaying";
import { LibraryHub, Playlist } from "../pages/Playlists";
import { Search as SearchPage } from "../pages/Search";
import { AddInputs, canPickFolder, pickFiles, pickFolder } from "./Add";
import { IconButton, useMedia } from "./common";
import { newPlaylist, SongMenu } from "./menu";
import { Mixer } from "./Mixer";
import { MiniPlayer, PlayerBar, Tabs } from "./PlayerBar";
import { Scroller } from "./SongList";

// fetched when first needed (the first visit stays small); the service worker has them offline
const Dialogs = lazy(() => import("./Dialogs").then((m) => ({ default: m.Dialogs })));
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

function MainMenu() {
  const app = useApp();
  const act = (value: string) => {
    if (value === "add") pickFiles();
    else if (value === "folder") pickFolder();
    else if (value === "stone" || value === "black") app.setLook(value);
    else app.set({ dialog: { kind: value as "mic" | "recordings" | "storage" | "about" | "shortcuts" } });
  };
  const item = (value: string, label: string, Icon: typeof Home) => (
    <MenuItem className="menu-item" value={value}>
      <Icon aria-hidden="true" />
      <span>{label}</span>
    </MenuItem>
  );
  return (
    <Menu onAction={act}>
      <MenuTrigger className="icon-btn" aria-label={t.menu} title={t.menu}>
        <MenuIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent className="menu" align="end">
        {item("add", t.addSongs, Plus)}
        {canPickFolder && item("folder", t.addFolder, FolderPlus)}
        <MenuSeparator className="menu-line" />
        {item("black", `${t.look}: ${t.black}`, app.ui.look === "black" ? Check : Circle)}
        {item("stone", `${t.look}: ${t.stone}`, app.ui.look === "stone" ? Check : Circle)}
        <MenuSeparator className="menu-line" />
        {item("mic", t.microphone, Mic)}
        {item("recordings", t.recordings, MicVocal)}
        <MenuSeparator className="menu-line" />
        {item("storage", t.storage, HardDrive)}
        {item("shortcuts", t.shortcuts, Keyboard)}
        {item("about", t.about, Info)}
      </MenuContent>
    </Menu>
  );
}

function Page() {
  const app = useApp();
  const { page, a, b } = app.ui.route;
  if (page === "search") return <SearchPage />;
  if (page === "playing") return <NowPlaying />;
  if (page === "sing") return <Suspense><SingPage /></Suspense>;
  if (page === "liked") return <Liked />;
  if (page === "history") return <History />;
  if (page === "albums" || page === "artists" || page === "genres") return <Grid key={page} kind={page} />;
  if (page === "group") return <Group kind={a as Kind} name={b} />;
  if (page === "playlist") return <Playlist id={Number(a)} />;
  if (page === "library") return <LibraryHub />;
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
                  <Page />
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
      <SongMenu />
      {app.ui.dialog && (
        <Suspense>
          <Dialogs />
        </Suspense>
      )}
      <ToastRegion className="toasts">
        {() => (
          <Toast className="toast">
            <div>
              <ToastTitle />
              <ToastDescription />
            </div>
            <ToastClose className="icon-btn" aria-label={t.close}>
              <X aria-hidden="true" />
            </ToastClose>
          </Toast>
        )}
      </ToastRegion>
    </div>
  );
}
