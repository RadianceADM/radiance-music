// What more than one screen does with a song or a playlist.
import type { App } from "../app";
import { say } from "../core";
import { t } from "../strings";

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
