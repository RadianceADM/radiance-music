// What the desktop's ui.rs does between the buttons and the sound: the queue (core's), the voice
// picked (it carries on to the next songs), the split queue (core's) and where you left off.
import { say, wasm, words } from "./core";
import { FX_OFF, type Engine, type Fx, type Parts } from "./audio";
import type { Db } from "./db";
import type { Library } from "./library";
import type { SplitPort, SplitStage } from "./splitter";
import { t } from "./strings";

export type Voice = "song" | "novocals" | "vocals";
const PARTS = ["music", "vocals"];

export interface PlayerUi {
  toast(text: string): void;
  /** Says how big the split models are; false: not now. */
  confirmModels(): Promise<boolean>;
}

export interface Splits {
  /** The ids whose parts are kept here. */
  list(): Promise<string[]>;
  get(id: string): Promise<Parts | null>;
  remove(id: string): Promise<void>;
}

interface Settings {
  volume: number;
  muted: boolean;
  voice: Voice;
  gains: number[];
  fx: Fx;
  models: boolean;
}

export class Player {
  queue = new wasm.WebSiteQueue();
  sliders = new wasm.WebSliders();
  splitQueue = new wasm.WebSplitQueue();
  current: string | null = null;
  /** Ids split already. */
  split = new Set<string>();
  progress: SplitStage | null = null;
  /** Sing's guide voice: the Vocals' gain while it's open (null: the Mixer's own). Never kept. */
  guide: number | null = null;
  settings: Settings = { volume: 1, muted: false, voice: "song", gains: [1, 1], fx: FX_OFF, models: false };
  version = 0;
  onChange = () => {};
  private turn = 0;
  private told = 0;
  /** Where to start the current song when it isn't loaded yet (restored after a reload). */
  private cued: number | null = null;
  /** The song the engine holds (a free one may still be on its way). */
  private loaded: string | null = null;
  private asked = new Set<string>();
  private allowing: Promise<boolean> | null = null;

  constructor(private library: Library, private db: Db, public engine: Engine, private splitter: SplitPort, private splits: Splits, private ui: PlayerUi) {
    engine.onEnded = () => void this.ended();
    engine.onChange = () => this.changed();
  }

  changed() {
    this.version++;
    this.onChange();
  }

  /** Last time's song, shown but not started. */
  get waiting() {
    return this.cued !== null;
  }
  parts(id: string) {
    return this.splits.get(id);
  }
  get playing() {
    return this.engine.playing;
  }
  get repeat() {
    return this.queue.repeat();
  }
  get shuffle() {
    return this.queue.shuffle();
  }
  get voice() {
    return this.settings.voice;
  }
  position() {
    return this.cued ?? (this.current ? this.engine.position() : 0);
  }
  duration() {
    return (this.current && this.library.get(this.current)?.seconds) || 0;
  }
  powers() {
    return this.engine.powers();
  }

  async load() {
    Object.assign(this.settings, await this.db.get<Partial<Settings>>("kv", "settings"));
    for (const id of await this.splits.list()) if (this.library.get(id)) this.split.add(id);
    PARTS.forEach((p, i) => this.sliders.set(p, this.settings.gains[i] ?? 1));
    this.engine.setVolume(this.settings.muted ? 0 : this.settings.volume);
    this.engine.setFx(this.settings.fx);
    const session = await this.db.get<{ queue: string; position: number; current: boolean }>("kv", "session");
    if (session) {
      this.queue = wasm.WebSiteQueue.fromJson(session.queue, [...this.library.songs.keys()]);
      const id = session.current ? this.queue.current() : undefined;
      if (id) {
        // last time's song, ready to go on from the same spot
        this.current = id;
        this.cued = session.position;
      }
    }
    this.changed();
  }

  async save() {
    await this.db.put("kv", { queue: this.queue.toJson(), position: this.position(), current: !!this.current }, "session");
  }

  private async saveSettings() {
    await this.db.put("kv", this.settings, "settings");
  }

  private seed() {
    return Math.floor(Math.random() * 2 ** 48) + 1;
  }

  private queueChanged() {
    this.changed();
    void this.save();
    this.splitAhead();
  }

  async playList(ids: string[], i = 0) {
    if (!ids.length) return;
    this.queue.playList(ids, i, this.library.counts(), this.seed());
    await this.playCurrent();
  }

  playShuffled(ids: string[]) {
    return this.playList(wasm.shuffleIds(ids, this.library.counts(), this.seed()), 0);
  }

  playAt(i: number) {
    this.queue.setIndex(i);
    return this.playCurrent();
  }

  /** A song played before: now, then the queue carries on. */
  async playAgain(id: string) {
    if (!this.current) return this.playList([id]);
    this.queue.insertNext(id);
    this.queue.setIndex(this.queue.index() + 1);
    await this.playCurrent();
  }

  private async playCurrent(at = 0, start = true) {
    const id = this.queue.current();
    const turn = ++this.turn;
    this.cued = null;
    if (!id) return this.stop();
    this.current = id;
    this.changed();
    try {
      // a free song still to be fetched: the song before stops at once
      if (!this.library.isKept(id)) {
        this.engine.unload();
        this.loaded = null;
      }
      const file = await this.library.file(id);
      if (turn !== this.turn) return;
      if (!file) throw new Error(t.fileGone);
      await this.engine.load(file, at);
      this.loaded = id;
      const parts = this.split.has(id) ? await this.splits.get(id) : null;
      if (turn !== this.turn) return;
      this.engine.setParts(parts);
      this.mix();
      if (start) {
        await this.engine.play();
        await this.library.played(id);
      }
    } catch (e) {
      if (turn !== this.turn) return;
      // (a browser that only plays right after a press: it's ready, and Play starts it)
      if ((e as Error).name !== "NotAllowedError") this.ui.toast(t.cantPlay(this.library.get(id)?.title ?? "", (e as Error).message));
    }
    this.queueChanged();
  }

  async toggle() {
    if (!this.current) return;
    if (this.cued !== null) return this.playCurrent(this.cued);
    // nothing loaded (a free song that couldn't be fetched): try again
    if (this.loaded !== this.current) return this.playCurrent();
    if (this.engine.playing) {
      this.engine.pause();
      await this.save();
    } else {
      await this.engine.play().catch((e) => this.ui.toast((e as Error).message));
    }
  }

  async play() {
    if (!this.engine.playing) await this.toggle();
  }
  pause() {
    if (this.engine.playing) void this.toggle();
  }

  seek(seconds: number) {
    if (this.cued !== null) this.cued = seconds;
    else this.engine.seek(seconds);
    this.changed();
    void this.save();
  }

  private stop() {
    this.turn++;
    this.current = null;
    this.cued = null;
    this.loaded = null;
    this.engine.unload();
    this.changed();
  }

  async skip(by: 1 | -1) {
    if (!this.current) return;
    const at = this.position();
    if (by > 0 && wasm.isEarlySkip(at, this.duration())) await this.library.skipped(this.current);
    const step = this.queue.skip(by, at);
    if (step === "restart") this.seek(0);
    else if (step === "play") await this.playCurrent();
    else if (by > 0) {
      this.engine.pause(); // the end of the list
      this.seek(0);
    }
  }

  private async ended() {
    if (this.queue.repeat() === "one") {
      this.engine.seek(0);
      await this.engine.play();
    } else if (this.queue.skip(1, 0) === "play") await this.playCurrent();
    else {
      this.engine.seek(0);
      this.changed();
      await this.save();
    }
  }

  setShuffle(on: boolean) {
    this.queue.setShuffle(on, this.library.counts(), this.seed());
    this.queueChanged();
  }

  cycleRepeat() {
    this.queue.cycleRepeat();
    this.queueChanged();
  }

  playNext(id: string) {
    if (!this.current) return void this.playList([id]);
    this.queue.insertNext(id);
    this.queueChanged();
    this.ui.toast(t.playsNext(this.library.get(id)?.title ?? ""));
  }

  enqueue(id: string) {
    if (!this.current) return void this.playList([id]);
    this.queue.push(id);
    this.queueChanged();
    this.ui.toast(t.addedToQueue(this.library.get(id)?.title ?? ""));
  }

  unqueue(i: number) {
    const playing = this.playing;
    const r = JSON.parse(this.queue.remove(i)) as { play: boolean; stop: boolean };
    if (r.play) void this.playCurrent(0, playing);
    else if (r.stop) this.stop();
    this.queueChanged();
  }

  move(from: number, to: number) {
    if (this.queue.moveItem(from, to, !!this.current)) this.queueChanged();
  }

  /** A song leaving the library: out of the queue, the split queue and the storage. */
  async forget(id: string) {
    const playing = this.playing;
    this.cancelSplit(id);
    const wasCurrent = this.current === id;
    const r = JSON.parse(this.queue.forget(id)) as { play: boolean; stop: boolean };
    if (wasCurrent) {
      this.stop();
      if (r.play) await this.playCurrent(0, playing);
    }
    this.split.delete(id);
    await this.splits.remove(id);
    await this.library.remove(id);
    this.queueChanged();
  }

  async forgetAll() {
    this.splitQueue.waiting().forEach((id) => this.splitQueue.drop(id));
    this.splitter.cancel();
    this.stop();
    for (const id of await this.splits.list()) await this.splits.remove(id);
    this.split.clear();
    this.queue = new wasm.WebSiteQueue();
    await this.library.removeAll();
    this.settings.models = false;
    this.changed();
  }

  // --- the Mixer ---------------------------------------------------------------------------------

  private sliderGains() {
    return Array.from(this.sliders.gainsFor(PARTS));
  }

  /** What's heard: the Mixer's sliders, with Sing's guide voice over the Vocals. */
  gains() {
    const gains = this.sliderGains();
    if (this.guide !== null) gains[1] = this.guide;
    return gains;
  }

  setGuide(gain: number | null) {
    this.guide = gain;
    this.mix();
    this.changed();
  }

  private mix() {
    const gains = this.gains();
    this.engine.mix(gains, gains.every((g) => g >= 0.999));
  }

  private mixed() {
    this.settings.voice = this.sliders.voice() as Voice;
    this.settings.gains = this.sliderGains();
    this.mix();
    this.changed();
    void this.saveSettings();
  }

  setVoice(voice: Voice) {
    this.sliders.setVoice(voice);
    this.settings.voice = voice;
    this.settings.gains = this.sliderGains();
    if (this.guide !== null) this.guide = this.settings.gains[1];
    this.mix();
    this.changed();
    void this.saveSettings();
    if (voice !== "song" && this.current && !this.split.has(this.current)) void this.requestSplit(this.current, true, true);
    this.splitAhead();
  }

  setGain(part: number, gain: number) {
    if (part === 1 && this.guide !== null) return this.setGuide(gain); // Sing's guide voice
    this.sliders.set(PARTS[part], gain);
    this.mixed();
  }

  setFx(change: Partial<Fx>) {
    this.settings.fx = { ...this.settings.fx, ...change };
    this.engine.setFx(this.settings.fx);
    this.changed();
    void this.saveSettings();
  }

  reset() {
    this.sliders.setVoice("song");
    this.setFx(FX_OFF);
    this.mixed();
  }

  setVolume(volume: number) {
    this.settings.volume = volume;
    this.settings.muted = false;
    this.engine.setVolume(volume);
    this.changed();
    void this.saveSettings();
  }

  setMuted(muted: boolean) {
    this.settings.muted = muted;
    this.engine.setVolume(muted ? 0 : this.settings.volume);
    this.changed();
    void this.saveSettings();
  }

  // --- splitting ---------------------------------------------------------------------------------

  /** The song playing and the next one, ready for the voice picked. */
  private splitAhead() {
    if (this.settings.voice === "song" || !this.current || !this.settings.models) return;
    if (!this.split.has(this.current)) void this.requestSplit(this.current, true);
    const next = this.queue.next();
    if (next && !this.split.has(next)) void this.requestSplit(next, false);
  }

  private allowModels() {
    if (this.settings.models) return Promise.resolve(true);
    return (this.allowing ??= this.ui.confirmModels().then((ok) => {
      this.allowing = null;
      this.settings.models = ok;
      void this.saveSettings();
      return ok;
    }));
  }

  async requestSplit(id: string, first: boolean, byHand = false) {
    if (this.split.has(id)) return;
    if (!(await this.allowModels())) {
      if (this.settings.voice !== "song") this.setVoice("song");
      return;
    }
    if (byHand) this.asked.add(id);
    const place = this.splitQueue.place(id);
    if (place === 0 || (place !== undefined && !first)) return;
    if (!this.splitQueue.ask(id, first)) return;
    this.changed();
    void this.runSplits();
    this.splitAhead();
  }

  cancelSplit(id: string) {
    this.asked.delete(id);
    if (this.splitQueue.now() === id) this.splitter.cancel();
    else this.splitQueue.drop(id);
    this.changed();
  }

  /** The Mixer's Turn Off: the song as it is, and no more waiting for its split. */
  voiceOff() {
    if (this.current) this.cancelSplit(this.current);
    const next = this.queue.next();
    if (next) this.cancelSplit(next);
    this.setVoice("song");
  }

  /** Redrawn a few times a second: the splitter says far more often than that. */
  private progressed(p: SplitStage) {
    const now = Date.now();
    const news = this.progress?.stage !== p.stage || now - this.told >= 150;
    this.progress = p;
    if (!news) return;
    this.told = now;
    this.changed();
  }

  private async runSplits() {
    const id = this.splitQueue.takeNext();
    if (!id) return;
    this.progress = { stage: "loading", done: 0 };
    this.changed();
    const title = this.library.get(id)?.title ?? "";
    try {
      const file = await this.library.file(id);
      if (file && (await this.splitter.split(id, file, (p) => this.progressed(p))) && this.library.get(id)) {
        this.split.add(id);
        if (this.current === id) {
          this.engine.setParts(await this.splits.get(id));
          this.mix();
        }
        if (this.asked.delete(id)) this.ui.toast(`${words.splitDoneTitle}: ${title}`);
      }
    } catch (e) {
      this.asked.delete(id);
      await this.splits.remove(id);
      const why = (e as Error).message;
      this.ui.toast(`${say("splitFailed", title)} ${why}`);
    } finally {
      this.progress = null;
      this.splitQueue.finish();
      this.changed();
      void this.runSplits();
    }
  }
}
