import { describe, expect, it, vi } from "vitest";
import type { Engine, Parts } from "../src/audio";
import { Player, type Splits } from "../src/player";
import type { SplitPort } from "../src/splitter";
import { file, fresh } from "./helpers";

class FakeEngine implements Engine {
  onEnded = () => {};
  onChange = () => {};
  playing = false;
  at = 0;
  loaded = "";
  parts: Parts | null = null;
  gains = [1, 1];
  full = true;
  async load(f: Blob, at: number) {
    this.loaded = (f as File).name;
    this.at = at;
    this.playing = false;
  }
  unload() {
    this.loaded = "";
    this.playing = false;
  }
  async play() {
    this.playing = true;
  }
  pause() {
    this.playing = false;
  }
  seek(s: number) {
    this.at = s;
  }
  position() {
    return this.at;
  }
  setParts(p: Parts | null) {
    this.parts = p;
  }
  mix(gains: number[], full: boolean) {
    this.gains = gains;
    this.full = full;
  }
  setVolume() {}
  setFx() {}
  sing(): never {
    throw new Error("no audio here");
  }
  transpose() {}
  powers() {
    return null;
  }
}

async function setup(confirm = true) {
  const { db, library } = await fresh();
  const ids: string[] = [];
  for (const n of ["a", "b", "c"]) ids.push((await library.add(file(`${n}.mp3`))).id);
  library.changed();
  const kept = new Set<string>();
  const splits: Splits = {
    list: async () => [...kept],
    get: async (id) => (kept.has(id) ? { frames: 1, music: new Blob(), vocals: new Blob() } : null),
    remove: async (id) => void kept.delete(id),
  };
  const asked: string[] = [];
  let finish: ((ok: boolean) => void) | null = null;
  const splitter: SplitPort = {
    split: (id) => {
      asked.push(id);
      return new Promise((done) => (finish = (ok) => (ok && kept.add(id), done(ok))));
    },
    cancel: () => finish?.(false),
  };
  const toasts: string[] = [];
  const ui = { toast: (s: string) => void toasts.push(s), confirmModels: vi.fn(async () => confirm) };
  const engine = new FakeEngine();
  const player = new Player(library, db, engine, splitter, splits, ui);
  await player.load();
  const tick = () => new Promise((r) => setTimeout(r, 30));
  return { db, library, player, engine, splitter, splits, ui, ids, asked, toasts, tick, done: async (ok = true) => (finish!(ok), await tick()) };
}

describe("the player", () => {
  it("plays a list, goes on when a song ends and counts the plays", async () => {
    const { player, engine, ids, library, tick } = await setup();
    await player.playList(ids, 0);
    expect([engine.loaded, engine.playing]).toEqual(["a.mp3", true]);
    engine.onEnded();
    await tick();
    expect(engine.loaded).toBe("b.mp3");
    expect(library.recentlyPlayed()).toEqual([ids[1], ids[0]]);
  });

  it("puts Play Next after the song and Add to Queue at the end", async () => {
    const { player, ids } = await setup();
    await player.playList([ids[0]], 0);
    player.enqueue(ids[1]);
    player.playNext(ids[2]);
    expect(player.queue.ids()).toEqual([ids[0], ids[2], ids[1]]);
    player.move(2, 1);
    expect(player.queue.ids()).toEqual([ids[0], ids[1], ids[2]]);
    player.unqueue(1);
    expect(player.queue.ids()).toEqual([ids[0], ids[2]]);
  });

  it("comes back after a reload with the song, the place in it and the queue", async () => {
    const t = await setup();
    await t.player.playList(t.ids, 1);
    t.player.seek(42);
    await t.player.save();
    const engine = new FakeEngine();
    const again = new Player(t.library, t.db, engine, t.splitter, t.splits, t.ui);
    await again.load();
    expect([again.current, again.position(), again.queue.ids(), engine.playing]).toEqual([t.ids[1], 42, t.ids, false]);
    await again.toggle();
    expect([engine.loaded, engine.at, engine.playing]).toEqual(["b.mp3", 42, true]);
  });

  it("splits the song and the next one once a voice is picked, and uses the parts", async () => {
    const t = await setup();
    await t.player.playList(t.ids, 0);
    t.player.setVoice("novocals");
    await t.tick();
    expect([t.asked, t.ui.confirmModels.mock.calls.length]).toEqual([[t.ids[0]], 1]);
    await t.done();
    expect([t.engine.parts !== null, t.engine.gains, t.engine.full]).toEqual([true, [1, 0], false]);
    expect(t.asked).toEqual([t.ids[0], t.ids[1]]);
    await t.done();
    await t.player.skip(1);
    expect([t.engine.loaded, t.engine.parts !== null, t.player.voice]).toEqual(["b.mp3", true, "novocals"]);
  });

  it("splits nothing when the download is refused, and goes back to the song", async () => {
    const t = await setup(false);
    await t.player.playList(t.ids, 0);
    t.player.setVoice("vocals");
    await t.tick();
    expect([t.asked, t.player.voice, t.engine.full]).toEqual([[], "song", true]);
  });

  it("cancels a split, and says when one fails", async () => {
    const t = await setup();
    await t.player.requestSplit(t.ids[0], true, true);
    await t.tick();
    t.player.cancelSplit(t.ids[0]);
    await t.tick();
    expect([t.player.split.size, t.player.splitQueue.now() ?? null]).toEqual([0, null]);
    t.splitter.split = () => Promise.reject(new Error("no room"));
    await t.player.requestSplit(t.ids[1], true, true);
    await t.tick();
    expect(t.toasts.at(-1)).toContain("no room");
  });

  it("forgets a removed song: the queue, its parts and the library", async () => {
    const t = await setup();
    await t.player.playList(t.ids, 0);
    await t.player.requestSplit(t.ids[0], true);
    await t.tick();
    await t.done();
    await t.player.forget(t.ids[0]);
    expect([t.player.queue.ids(), t.player.current, t.engine.loaded, await t.splits.list(), t.library.songs.size]).toEqual([[t.ids[1], t.ids[2]], t.ids[1], "b.mp3", [], 2]);
    await t.player.forgetAll();
    expect([t.player.current, t.library.songs.size, t.player.queue.ids()]).toEqual([null, 0, []]);
  });
});
