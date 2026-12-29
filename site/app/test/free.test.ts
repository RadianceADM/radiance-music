import { describe, expect, it } from "vitest";
import { Db } from "../src/db";
import { FREE, type FreeSong } from "../src/free/songs";
import { Library } from "../src/library";
import { isInterface } from "../src/sing/words";
import { sha256 } from "../src/library";
import { file, probe } from "./helpers";

// CC0, the maker's own public domain dedication, or CC BY: nothing else may be on a site with ads
const ALLOWED = [/^https:\/\/creativecommons\.org\/publicdomain\/(zero\/1\.0|mark\/1\.0)\/$/, /^https:\/\/creativecommons\.org\/licenses\/by\/[1-4]\.\d\/$/];

describe("the catalogue of free songs", () => {
  it("holds only licences a site with ads may use", () => {
    for (const s of FREE) {
      expect(ALLOWED.some((a) => a.test(s.licenceUrl)), `${s.title}: ${s.licenceUrl}`).toBe(true);
      expect(s.licence, s.title).toMatch(/^(CC0|CC BY \d\.\d|Public domain)/);
    }
  });

  it("has every field filled, once per song", () => {
    for (const s of FREE) {
      for (const [k, v] of Object.entries(s)) expect(v, `${s.title}.${k}`).toBeTruthy();
      for (const k of ["sha256", "sourceSha256"] as const) expect(s[k], `${s.title}.${k}`).toMatch(/^[0-9a-f]{64}$/);
      expect(s.source).toMatch(/^https:\/\//);
      expect(s.checked).toMatch(/^\d{4}-\d\d-\d\d$/);
    }
    for (const k of ["file", "title", "sha256"] as const) expect(new Set(FREE.map((s) => s[k])).size).toBe(FREE.length);
    expect(FREE.length).toBeGreaterThanOrEqual(20);
    expect(FREE.reduce((n, s) => n + s.size, 0)).toBeLessThanOrEqual(100e6);
  });
});

let n = 0;
async function shelf(body = "a free song", fetched = body) {
  const blob = new File([body], "one.mp3");
  const song: FreeSong = { ...FREE[0], file: "one.mp3", title: "One", artist: "Someone", sha256: await sha256(blob) };
  const db = await Db.open(`free-${++n}`);
  const asked: string[] = [];
  let clock = 1000;
  const make = () => new Library(db, probe, () => ++clock, [song], async (s) => (asked.push(s.file), new File([fetched], s.file)));
  const library = make();
  await library.load();
  return { db, library, song, asked, make, id: song.sha256 };
}

describe("a free song in the library", () => {
  it("is known but not listed until the person does something with it", async () => {
    const { library, id, asked } = await shelf();
    expect(library.get(id)?.title).toBe("One");
    expect([library.count(), library.all(), library.recentlyAdded(), library.liked()]).toEqual([0, [], [], []]);
    expect(asked).toEqual([]);
  });

  it("joins when liked, listed, played or given lyrics, and stays after a reload", async () => {
    for (const act of [
      (l: Library, id: string) => l.setLiked(id, true),
      (l: Library, id: string) => l.newPlaylist("Mine", [id]),
      async (l: Library, id: string) => l.addToPlaylist(await l.newPlaylist("Mine"), id),
      (l: Library, id: string) => l.played(id),
      (l: Library, id: string) => l.setLyrics(id, "words"),
    ]) {
      const { library, id, make } = await shelf();
      await act(library, id);
      expect(library.all()).toEqual([id]);
      const again = make();
      await again.load();
      expect(again.all()).toEqual([id]);
      expect(again.isKept(id)).toBe(false);
    }
  });

  it("is fetched once, when first needed, and kept", async () => {
    const { library, id, asked, make } = await shelf();
    const [a, b] = await Promise.all([library.file(id), library.file(id)]);
    expect([await a!.text(), await b!.text()]).toEqual(["a free song", "a free song"]);
    expect(library.isKept(id)).toBe(true);
    await library.file(id);
    expect(asked).toEqual(["one.mp3"]);
    const again = make();
    await again.load();
    expect(await (await again.file(id))!.text()).toBe("a free song");
    expect(asked).toHaveLength(1);
  });

  it("is refused when what arrives isn't the file in the catalogue", async () => {
    const { library, id } = await shelf("right", "wrong");
    await expect(library.file(id)).rejects.toThrow("damaged");
    expect(library.isKept(id)).toBe(false);
  });

  it("still plays when there's no room to keep it", async () => {
    const { library, id, db } = await shelf();
    let said = 0;
    library.onFull = () => said++;
    db.write = async () => {
      throw new DOMException("full", "QuotaExceededError");
    };
    expect(await (await library.file(id))!.text()).toBe("a free song");
    expect([said, library.isKept(id)]).toEqual([1, false]);
  });

  it("goes back to the shelf when removed, or when everything is", async () => {
    const { library, id } = await shelf();
    await library.file(id);
    await library.setLiked(id, true);
    await library.remove(id);
    expect([library.count(), library.get(id)?.liked, library.isKept(id)]).toEqual([0, 0, false]);
    await library.add(file("mine.mp3"));
    await library.file(id);
    await library.removeAll();
    expect([library.count(), library.get(id)?.title, library.isKept(id)]).toEqual([0, "One", false]);
  });

  it("isn't kept when it was removed while on its way", async () => {
    const { library, id } = await shelf();
    const coming = library.file(id);
    await library.remove(id);
    await coming;
    expect([library.isKept(id), library.count()]).toEqual([false, 0]);
  });
});

describe("Sing's late words", () => {
  it("speak of an interface's monitor only where there is one", () => {
    expect(isInterface("Scarlett 2i2 USB Analog Stereo", 0)).toBe(true);
    expect(isInterface("UMC204HD 192k", 0)).toBe(true);
    expect(isInterface("Line In", 1)).toBe(true);
    for (const laptop of ["", "Default", "Built-in Audio Analog Stereo", "Microphone (Realtek(R) Audio)", "MacBook Pro Microphone", "USB PnP Sound Device", "AirPods"]) expect(isInterface(laptop, 0), laptop).toBe(false);
  });
});
