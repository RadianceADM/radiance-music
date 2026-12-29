// A song's menu (core's, as the desktop's): one for the whole app, opened by right-click, long
// press, the Menu key or a row's More button.
import { Fragment } from "react";
import { createMenuController, Menu, MenuContent, MenuItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger } from "@ui-sdk/react/menu";
import { ChevronRight, Disc3, Heart, HeartOff, Info, ListEnd, ListMinus, ListPlus, ListStart, MicVocal, PenLine, Play, Scissors, Text, Trash2, User } from "lucide-react";
import { useApp, type App, type SongPlace } from "../app";
import { say, words } from "../core";
import { t } from "../strings";

export const songMenu = createMenuController<SongPlace>();

const ICONS: Record<string, typeof Play> = {
  play: Play, playNext: ListStart, enqueue: ListEnd, unqueue: ListMinus, removeFromPlaylist: ListMinus, addToPlaylist: ListPlus, newPlaylist: ListPlus,
  like: Heart, unlike: HeartOff, split: Scissors, goArtist: User, goAlbum: Disc3, lyrics: Text, editLyrics: PenLine,
};

export function newPlaylist(app: App, song?: string) {
  app.askName(t.newPlaylist, t.create, say("nextPlaylist", "", app.library.playlists.length), (name) => {
    void app.library.newPlaylist(name, song ? [song] : []).then((id) => app.go("playlist", id));
  });
}

export async function removeSong(app: App, id: string) {
  const title = app.library.get(id)?.title ?? "";
  if (await app.confirm(say("removeTitle", title), t.removeSongBody, t.remove)) await app.player.forget(id);
}

export function toggleLike(app: App, id: string) {
  const s = app.library.get(id);
  if (!s) return;
  void app.library.setLiked(id, !s.liked);
}

function run(app: App, song: SongPlace, value: string) {
  const [action, arg = ""] = value.split("\u0000");
  const { id } = song;
  const player = app.player;
  if (action === "play") song.play();
  else if (action === "playNext") player.playNext(id);
  else if (action === "enqueue") player.enqueue(id);
  else if (action === "unqueue") player.unqueue(song.index);
  else if (action === "removeFromPlaylist") void app.library.removeFromPlaylist(Number(arg), id);
  else if (action === "addToPlaylist") {
    const name = app.library.playlists.find((p) => p.id === Number(arg))?.name ?? "";
    void app.library.addToPlaylist(Number(arg), id).then(async (added) => (await import("@ui-sdk/react/toast")).toast(say(added ? "addedTo" : "alreadyIn", name)));
  } else if (action === "newPlaylist") newPlaylist(app, id);
  else if (action === "like" || action === "unlike") toggleLike(app, id);
  else if (action === "split") void player.requestSplit(id, true, true);
  else if (action === "goArtist" || action === "goAlbum") {
    app.set({ search: arg });
    app.go("search");
  } else if (action === "lyrics") app.set({ dialog: { kind: "lyrics", id } });
  else if (action === "editLyrics") app.set({ dialog: { kind: "editLyrics", id } });
  else if (action === "info") app.set({ dialog: { kind: "info", id } });
  else if (action === "remove") void removeSong(app, id);
}

function Items({ app, song }: { app: App; song: SongPlace }) {
  const s = app.library.get(song.id);
  if (!s) return null;
  const busy = app.player.splitQueue.place(song.id) !== undefined;
  const sections = app.library.menu(song.id, song.place, app.player.split.has(song.id) ? 2 : 0, busy);
  const item = (action: string, label: string, arg: string | number | null = null) => {
    const Icon = ICONS[action] ?? MicVocal;
    return (
      <MenuItem key={`${action}${arg}`} className="menu-item" value={`${action}\u0000${arg ?? ""}`}>
        <Icon aria-hidden="true" />
        <span>{label}</span>
      </MenuItem>
    );
  };
  return (
    <>
      {sections.map((section, i) => {
        const lists = section.filter((x) => x.action === "addToPlaylist" || x.action === "newPlaylist");
        const rest = section.filter((x) => !lists.includes(x));
        return (
          <Fragment key={i}>
            {i > 0 && <MenuSeparator className="menu-line" />}
            {rest.map((x) => item(x.action, x.action === "unlike" ? t.unlike : x.label, x.arg))}
            {lists.length > 0 && (
              <MenuSub>
                <MenuSubTrigger className="menu-item">
                  <ListPlus aria-hidden="true" />
                  <span>{words.addToPlaylist}</span>
                  <ChevronRight className="end" aria-hidden="true" />
                </MenuSubTrigger>
                <MenuSubContent className="menu">{lists.map((x) => item(x.action, x.label, x.arg))}</MenuSubContent>
              </MenuSub>
            )}
          </Fragment>
        );
      })}
      <MenuSeparator className="menu-line" />
      <MenuItem className="menu-item" value={"info\u0000"}>
        <Info aria-hidden="true" />
        <span>{t.trackInfo}</span>
      </MenuItem>
      <MenuItem className="menu-item" value={"remove\u0000"}>
        <Trash2 aria-hidden="true" />
        <span>{words.removeFromLibrary}</span>
      </MenuItem>
    </>
  );
}

export function SongMenu() {
  const app = useApp();
  return (
    <Menu controller={songMenu} onAction={(value) => run(app, songMenu.getPayload() as SongPlace, value)}>
      <MenuContent<SongPlace> className="menu" collisionPadding={8}>{(state) => (state.payload ? <Items app={app} song={state.payload as SongPlace} /> : null)}</MenuContent>
    </Menu>
  );
}
