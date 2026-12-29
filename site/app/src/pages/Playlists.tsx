// A playlist's page, and (on a narrow screen) the Library tab that lists what the sidebar does.
import { Clock, Disc3, HardDrive, Heart, LayoutGrid, ListMusic, ListPlus, Pencil, Play, Shuffle, Trash2, User, Gift } from "lucide-react";
import { href, useApp } from "../app";
import { say, words } from "../core";
import { t } from "../strings";
import { AdSlot, Empty } from "../ui/common";
import { newPlaylist } from "../ui/actions";
import { ROW, SongRow, Virtual } from "../ui/SongList";

export function Playlist({ id }: { id: number }) {
  const app = useApp();
  const { library, player } = app;
  const list = library.playlists.find((p) => p.id === id);
  if (!list) return <div className="page"><h1>{t.playlists}</h1><Empty icon={<ListMusic />} title={t.groupGone} /></div>;
  const ids = list.songs;
  return (
    <div className="page">
      <h1>{list.name}</h1>
      <div className="section-head">
        <p className="dim">{say("songs", "", ids.length)}</p>
        <button type="button" className="btn primary" disabled={!ids.length} onClick={() => void player.playList(ids, 0)}><Play aria-hidden="true" />{t.play}</button>
        <button type="button" className="btn" disabled={!ids.length} onClick={() => void player.playShuffled(ids)}><Shuffle aria-hidden="true" />{t.shuffle}</button>
        <button type="button" className="btn" onClick={() => app.askName(t.rename, t.save, list.name, (name) => void library.renamePlaylist(id, name))}><Pencil aria-hidden="true" />{t.rename}</button>
        <button
          type="button"
          className="btn"
          title={words.playlistDeleteTip}
          onClick={async () => {
            if (await app.confirm(say("deletePlaylistTitle", list.name), words.playlistDeleteBody, t.delete)) {
              await library.deletePlaylist(id);
              app.go("home");
            }
          }}
        >
          <Trash2 aria-hidden="true" />{t.delete}
        </button>
      </div>
      <AdSlot name="playlist" />
      {!ids.length ? (
        <Empty icon={<ListPlus />} title={words.playlistEmpty} />
      ) : (
        <Virtual
          label={list.name}
          count={ids.length}
          size={ROW}
          render={(i) => <SongRow id={ids[i]} index={i} place={`playlist:${id}`} now={ids[i] === player.current} onPlay={() => void player.playList(ids, i)} onMove={(from, to) => void library.movePlaylist(id, from, to)} />}
        />
      )}
    </div>
  );
}

export function LibraryHub() {
  const app = useApp();
  return (
    <div className="page">
      <h1>{t.library}</h1>
      <nav className="hub" aria-label={t.library}>
        {(
          [
            ["liked", t.liked, Heart],
            ["history", t.history, Clock],
            ["albums", t.albums, Disc3],
            ["artists", t.artists, User],
            ["genres", t.genres, LayoutGrid],
            ["free", t.free, Gift],
          ] as const
        ).map(([to, label, Icon]) => (
          <a key={to} href={href(to)}><Icon aria-hidden="true" /><span>{label}</span></a>
        ))}
      </nav>
      <h2>{t.playlists}</h2>
      <nav className="hub" aria-label={t.playlists}>
        {app.library.playlists.map((p) => (
          <a key={p.id} href={href("playlist", p.id)}><ListMusic aria-hidden="true" /><span>{p.name}</span><span className="dim">{say("songs", "", p.songs.length)}</span></a>
        ))}
        <button type="button" onClick={() => newPlaylist(app)}><ListPlus aria-hidden="true" /><span>{t.newPlaylist}</span></button>
        <button type="button" onClick={() => app.set({ dialog: { kind: "storage" } })}><HardDrive aria-hidden="true" /><span>{t.storage}</span></button>
      </nav>
      <p className="dim stays">{t.stays}</p>
      <AdSlot name="library" />
    </div>
  );
}
