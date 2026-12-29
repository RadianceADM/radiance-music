import { describe, expect, it } from "vitest";
import { Library } from "../src/library";
import { file, fresh, probe } from "./helpers";

describe("the library", () => {
  it("keeps one song for the same file twice, and names it from the file name", async () => {
    const { library } = await fresh();
    const a = await library.add(file("Sine Waves - Cedar Road.mp3"));
    const b = await library.add(file("copy.mp3", "Sine Waves - Cedar Road.mp3"));
    expect([a.added, b.added, a.id === b.id, library.songs.size]).toEqual([true, false, true, 1]);
    expect(library.get(a.id)).toMatchObject({ title: "Cedar Road", artist: "Sine Waves", seconds: 120, format: "MP3" });
  });

  it("refuses a file the browser can't play, keeping nothing", async () => {
    const { library } = await fresh();
    await expect(library.add(file("broken.mp3"))).rejects.toThrow("unreadable");
    expect(library.songs.size).toBe(0);
  });

  it("takes a .lrc for a song already here that has no lyrics", async () => {
    const { library } = await fresh();
    const { id } = await library.add(file("a.mp3"));
    await library.add(file("a.mp3"), "[00:01.00]line");
    expect(library.get(id)!.lyrics).toBe("[00:01.00]line");
  });

  it("orders A to Z, liked newest first, and keeps it all across a reload", async () => {
    const { db, library } = await fresh();
    const [c, a, b] = [await library.add(file("Cedar.mp3")), await library.add(file("Amber.mp3")), await library.add(file("Blue.mp3"))];
    await library.setLiked(c.id, true);
    await library.setLiked(a.id, true);
    await library.played(b.id);
    await library.played(b.id); // the same one right again isn't another play
    const list = await library.newPlaylist("  Road trip ", [a.id]);
    const again = new Library(db, probe);
    await again.load();
    expect(again.all()).toEqual([a.id, b.id, c.id]);
    expect(again.liked()).toEqual([a.id, c.id]);
    expect(again.likedAz()).toEqual([a.id, c.id]);
    expect(again.recentlyPlayed()).toEqual([b.id]);
    expect(again.get(b.id)!.plays).toBe(1);
    expect(again.playlists).toEqual([{ id: list, name: "Road trip", songs: [a.id] }]);
    expect(again.search(again.all(), "ced")).toEqual([c.id]);
  });

  it("adds, moves, removes and deletes in playlists", async () => {
    const { library } = await fresh();
    const ids = [];
    for (const n of ["a", "b", "c"]) ids.push((await library.add(file(`${n}.mp3`))).id);
    const [a, b, c] = ids;
    const list = await library.newPlaylist("x");
    for (const id of ids) expect(await library.addToPlaylist(list, id)).toBe(true);
    expect(await library.addToPlaylist(list, a)).toBe(false);
    await library.movePlaylist(list, 2, 0);
    expect(library.playlists[0].songs).toEqual([c, a, b]);
    await library.movePlaylist(list, 0, 3);
    expect(library.playlists[0].songs).toEqual([a, b, c]);
    await library.removeFromPlaylist(list, b);
    await library.renamePlaylist(list, "  ");
    expect(library.playlists[0]).toMatchObject({ name: "x", songs: [a, c] });
    await library.deletePlaylist(list);
    expect(library.playlists).toEqual([]);
  });

  it("removes a song from everywhere, and then everything", async () => {
    const { db, library } = await fresh();
    const a = (await library.add(file("a.mp3"))).id;
    const b = (await library.add(file("b.mp3"))).id;
    await library.newPlaylist("x", [a, b]);
    await library.played(a);
    await library.remove(a);
    expect([library.all(), library.recentlyPlayed(), library.playlists[0].songs]).toEqual([[b], [], [b]]);
    expect(await db.get("files", a)).toBeUndefined();
    await library.removeAll();
    expect([library.songs.size, library.playlists.length, await db.get("files", b)]).toEqual([0, 0, undefined]);
  });

  it("says a full disk as the browser does, with nothing half kept", async () => {
    const { db, library } = await fresh();
    db.write = () => Promise.reject(new DOMException("full", "QuotaExceededError"));
    await expect(library.add(file("a.mp3"))).rejects.toMatchObject({ name: "QuotaExceededError" });
    expect(library.songs.size).toBe(0);
  });
});
