// Sing's moving parts, as the desktop's page and session (src/ui/sing_page.rs, engine karaoke/):
// Headphones or Speakers the first time, a song not split yet split first, the mic through the apps'
// voice chain in the audio thread, the key and guide, the score, the take. The mic is asked for only
// once Sing is pressed, and let go (every track stopped) when Sing closes.
import { toast } from "../ui/notify";
import { parseRoute, type App } from "../app";
import { wasm } from "../core";
import { isInterface, w } from "./words";

export type Stage = "closed" | "asking" | "unsplit" | "splitting" | "singing";

export interface Mic {
  input: string | null;
  channel: number;
  output: string | null;
  hearMyself: boolean;
  /** Asked on the first Sing. */
  headphones: boolean | null;
  nudgeMs: number;
  tuneOn: boolean;
  strength: number;
  humanize: number;
  reverb: number;
  gainDb: number;
}

// (core's VoiceSettings defaults; Hear Myself stays off until headphones are said)
export const MIC: Mic = { input: null, channel: 0, output: null, hearMyself: false, headphones: null, nudgeMs: 0, tuneOn: true, strength: 0.6, humanize: 0.5, reverb: 0.25, gainDb: 0 };

export interface Kept {
  guide?: string;
  root?: number;
  minor?: boolean;
  /** The singer chose the key. */
  fixed?: boolean;
  best?: number;
}

export interface Take {
  n?: number;
  name: string;
  at: number;
  score: number;
  song: string;
  blob: Blob;
}

/** Your own voice later than this (ms) is heard as an echo (core's LATE_MS). */
const LATE_MS = 20;
const base = () => new URL("./", document.baseURI);

export class Sing {
  stage: Stage = "closed";
  song: string | null = null;
  note = "";
  mic: Mic = { ...MIC };
  /** The song being sung now (null: none, or the last one is over). */
  sung: InstanceType<typeof wasm.WebSung> | null = null;
  semis = 0;
  micOn = false;
  micError = "";
  private noMic = false;
  private lost = false;
  private howl = false;
  level = 0;
  /** Mic to ear, ms, as the browser reports it (0: not measured). */
  measured = 0;
  private voiceDelay = 0;
  recording = false;
  card: { title: string; score: number; best: number; newBest: boolean } | null = null;
  /** A take the storage had no room for. */
  unsaved: { name: string; blob: Blob } | null = null;
  version = 0;
  private listeners = new Set<() => void>();
  private stream: MediaStream | null = null;
  private context: AudioContext | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  private voice: AudioWorkletNode | null = null;
  private hear: GainNode | null = null;
  private take: { node: AudioWorkletNode; pieces: Int16Array[]; song: AudioNode; done: () => void; over: Promise<void>; playing: boolean } | null = null;
  private modules = new WeakMap<AudioContext, Promise<ArrayBuffer>>();
  private gen = 0;
  private beginning = 0;
  private asking = false;
  private retried = 0;
  private timer: ReturnType<typeof setInterval> | undefined;
  private worker: Worker | null = null;
  private jobs = new Map<number, { done: (v: any) => void; fail: (e: Error) => void }>();
  private job = 0;
  private sink = "";
  private loaded: Promise<void>;

  constructor(private app: App) {
    this.loaded = app.db.get<Partial<Mic>>("kv", "mic").then((m) => void Object.assign(this.mic, m));
    addEventListener("pagehide", () => this.close());
    navigator.mediaDevices?.addEventListener("devicechange", () => {
      if (this.stage === "singing" && this.noMic) void this.startMic();
    });
  }

  subscribe = (f: () => void) => {
    this.listeners.add(f);
    return () => void this.listeners.delete(f);
  };

  private changed() {
    this.version++;
    for (const f of this.listeners) f();
  }

  private get player() {
    return this.app.player;
  }

  /** The banner's words ("": none). */
  get say() {
    const said = wasm.singSay(this.howl, this.noMic, this.lost, this.late);
    // the core's late words are about an interface's monitor: most people here have none
    return this.late && !this.interfaceMic && said === wasm.singSay(false, false, false, true) ? w.lateWeb : said;
  }
  get interfaceMic() {
    return isInterface(this.stream?.getAudioTracks()[0]?.label ?? "", this.mic.channel);
  }
  get late() {
    return this.mic.hearMyself && this.micOn && this.measured > LATE_MS;
  }

  /** Where the song is, as heard (the transposer holds it back a moment). */
  at() {
    const late = this.semis ? wasm.transposeDelay(this.context?.sampleRate ?? 44100) : 0;
    return Math.max(0, this.player.position() - late);
  }

  // --- open, split, sing, close ---------------------------------------------------------------

  /** The Sing button. */
  async open() {
    await this.loaded;
    const id = this.player.current;
    if (!id) return void toast(w.playFirst);
    this.app.go("sing");
    if (this.stage !== "closed") return;
    if (this.player.waiting) await this.player.toggle(); // last time's song, shown but not started
    clearInterval(this.timer);
    this.timer = setInterval(() => this.tick(), 33);
    if (this.mic.headphones === null) {
      this.stage = "asking";
      this.changed();
    } else await this.begin(id, true);
  }

  /** The first Sing's answer. */
  async listenOn(headphones: boolean) {
    if (this.stage !== "asking") return;
    this.set({ headphones, hearMyself: headphones });
    const id = this.player.current;
    if (id) await this.begin(id, true);
    else this.close();
  }

  /** Sing for `id`: split first if it must be, else its key and guide, the mic, the guide voice down. */
  private async begin(id: string, auto: boolean) {
    const turn = ++this.beginning;
    this.song = id;
    this.note = "";
    this.sung = null;
    this.setSemis(0);
    if (!this.player.split.has(id)) {
      const busy = this.player.splitQueue.place(id) !== undefined;
      this.stage = busy ? "splitting" : "unsplit";
      this.changed();
      if (!busy && auto) await this.split();
      return;
    }
    this.stage = "singing";
    const sung = new wasm.WebSung();
    this.sung = sung;
    // the guide voice starts off (the singer's part is yours); the next songs keep it where it's put
    if (this.player.guide === null) this.player.setGuide(0);
    this.changed();
    const kept = (await this.app.db.get<Kept>("kv", `sing:${id}`)) ?? {};
    if (turn !== this.beginning) return;
    if (kept.fixed) sung.pickKey(kept.root!, !!kept.minor);
    try {
      let { guide, root, minor } = kept;
      if (guide === undefined) {
        const parts = await this.player.parts(id);
        if (!parts) throw new Error("the song's parts aren't here");
        const found = await this.work<{ guide: string; root: number; minor: boolean }>({ type: "prepare", music: parts.music, vocals: parts.vocals, rate: 44100 });
        guide = found.guide;
        if (!kept.fixed) ({ root, minor } = found);
        await this.keep(id, { guide, root, minor });
      }
      if (turn !== this.beginning) return;
      sung.ready(guide!, root ?? 0, !!minor);
    } catch (e) {
      console.warn(`sing: no key or guide: ${(e as Error).message}`);
      if (turn !== this.beginning) return;
      sung.pickKey(-1, false);
    }
    this.tell();
    this.changed();
    // a mic that goes on from the song before stays; else it starts
    if (!this.micOn) await this.startMic();
  }

  /** Split and Sing. */
  async split() {
    const id = this.song;
    if (!id) return;
    this.note = "";
    await this.player.requestSplit(id, true, true);
    if (this.song !== id || this.stage === "closed" || this.stage === "singing") return;
    this.stage = this.player.splitQueue.place(id) !== undefined ? "splitting" : "unsplit";
    this.changed();
  }

  /** Done Singing, or another page opened: the mic off, the song as it was. */
  close() {
    if (this.stage === "closed") return;
    this.endSong();
    this.stage = "closed";
    this.beginning++;
    this.song = null;
    this.sung = null;
    clearInterval(this.timer);
    this.release();
    this.micError = "";
    this.noMic = false;
    this.player.setGuide(null);
    this.setSemis(0);
    void this.output(null);
    this.changed();
  }

  /** This song's singing ends: a take stops; a song sung to its end gets its score card. */
  private endSong() {
    void this.stopRecording();
    const { sung, song } = this;
    if (!sung || !song || !sung.sang() || !sung.sungThrough()) return;
    const score = sung.score();
    const title = this.app.library.get(song)?.title ?? "";
    this.sung = null;
    void this.app.db.get<Kept>("kv", `sing:${song}`).then(async (kept) => {
      const newBest = kept?.best === undefined || score > kept.best;
      if (newBest) await this.keep(song, { best: score });
      this.card = { title, score, best: newBest ? score : kept!.best!, newBest };
      this.changed();
    });
  }

  /** The take the storage had no room for, to a file: then it's safe. */
  saveUnsaved(save: (blob: Blob, name: string) => void) {
    if (this.unsaved) save(this.unsaved.blob, this.unsaved.name);
    this.unsaved = null;
    this.changed();
  }

  cardSeen() {
    this.card = null;
    this.changed();
  }

  private async keep(id: string, change: Kept) {
    const kept = (await this.app.db.get<Kept>("kv", `sing:${id}`)) ?? {};
    await this.app.db.put("kv", { ...kept, ...change }, `sing:${id}`).catch(() => {});
  }

  /** While Sing is open: the song moving on or ending, a split that's landed, a lost mic. */
  private tick() {
    if (parseRoute(location.hash).page !== "sing") {
      // (the address changes a moment after the button: only a page really left closes Sing)
      return this.close();
    }
    const cur = this.player.current;
    const playing = this.player.playing;
    if (this.take && this.take.playing !== playing) this.take.node.port.postMessage({ type: "playing", on: (this.take.playing = playing) });
    if (this.lost && performance.now() - this.retried > 1000) {
      this.retried = performance.now();
      void this.startMic(true);
    }
    if (this.stage === "singing") {
      const sung = this.sung;
      if (!sung) {
        if (cur && playing) void this.begin(cur, true); // the last song is over: the next one played is sung
        return;
      }
      const at = this.at();
      const length = this.player.duration();
      const moved = cur !== this.song;
      const over = sung.startedOver(at);
      const last = sung.lastAt();
      const ended = !playing && last > 0 && (at >= length - 0.5 || (at < 0.5 && last >= length - 1.5));
      if (moved || over || ended || !cur) {
        const next = cur && (moved || over) ? cur : null;
        this.endSong();
        this.sung = null;
        if (next) void this.begin(next, playing);
        else this.changed();
      } else sung.tick(at);
    } else if ((this.stage === "unsplit" || this.stage === "splitting") && cur) {
      if (cur !== this.song || this.player.split.has(cur)) void this.begin(cur, playing);
      else if (this.stage === "splitting" && this.player.splitQueue.place(cur) === undefined) {
        this.stage = "unsplit";
        this.note = w.splitFailed;
        this.changed();
      }
    }
  }

  // --- the mic ----------------------------------------------------------------------------------

  private modulesFor(context: AudioContext) {
    let wasmBytes = this.modules.get(context);
    if (!wasmBytes) {
      wasmBytes = context.audioWorklet.addModule(new URL("engine/sing-worklet.js", base())).then(async () => (await fetch(new URL("engine/pkg/radiance_web_bg.wasm", base()))).arrayBuffer());
      wasmBytes.catch(() => this.modules.delete(context));
      this.modules.set(context, wasmBytes);
    }
    return wasmBytes;
  }

  /** Lets go of the mic: every track stopped. */
  private release() {
    this.gen++;
    this.stopStream();
    this.lost = false;
    this.howl = false;
    this.level = 0;
  }

  private stopStream() {
    for (const track of this.stream?.getTracks() ?? []) {
      track.onended = null;
      track.stop();
    }
    this.voice?.port.postMessage({ type: "stop" });
    this.source?.disconnect();
    this.voice?.disconnect();
    this.hear?.disconnect();
    this.stream = this.source = this.voice = this.hear = null;
    this.micOn = false;
    delete document.documentElement.dataset.mic;
  }

  /** (Re)starts the mic as the settings say. `again`: trying a lost mic back, quietly. */
  async startMic(again = false) {
    if (this.asking) return;
    const gen = ++this.gen;
    this.stopStream();
    if (!again) {
      this.micError = "";
      this.noMic = false;
      this.lost = false;
    }
    if (!isSecureContext || !navigator.mediaDevices?.getUserMedia) return this.failed(w.insecure);
    let stream: MediaStream;
    this.asking = true;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        // the voice as it is: a call's processing makes it thin
        audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: { ideal: 2 }, ...(this.mic.input ? { deviceId: { exact: this.mic.input } } : {}) },
      });
    } catch (e) {
      if (gen !== this.gen || again) return;
      const { name, message } = e as Error;
      if (name === "NotFoundError" || name === "OverconstrainedError") {
        this.noMic = true;
        return this.changed();
      }
      return this.failed(name === "NotAllowedError" || name === "SecurityError" ? w.denied : w.micFailed(message));
    } finally {
      this.asking = false;
    }
    // Sing closed, or started again, while the browser asked: not wanted any more
    if (gen !== this.gen) return stream.getTracks().forEach((t) => t.stop());
    this.stream = stream;
    try {
      const { context } = await this.player.engine.sing();
      const wasmBytes = await this.modulesFor(context);
      if (gen !== this.gen) return stream.getTracks().forEach((t) => t.stop());
      this.context = context;
      const source = context.createMediaStreamSource(stream);
      const voice = new AudioWorkletNode(context, "voice", { numberOfInputs: 1, outputChannelCount: [1], channelCount: 2, channelCountMode: "explicit", channelInterpretation: "discrete", processorOptions: { wasm: wasmBytes } });
      const hear = context.createGain();
      source.connect(voice).connect(hear).connect(context.destination);
      voice.port.onmessage = ({ data }) => this.heard(data);
      Object.assign(this, { source, voice, hear });
      const track = stream.getAudioTracks()[0];
      voice.port.postMessage({ type: "channel", channel: Math.min(this.mic.channel, (track.getSettings().channelCount ?? 1) - 1) });
      track.onended = () => {
        this.stopStream();
        this.lost = true;
        this.retried = performance.now();
        this.changed();
      };
      this.micOn = true;
      this.lost = false;
      document.documentElement.dataset.mic = "on";
      this.tell();
      this.measure();
      await this.output(this.mic.output);
      if (this.take) voice.connect(this.take.node, 0, 1);
    } catch (e) {
      if (gen !== this.gen) return;
      this.stopStream();
      return this.failed(w.micFailed((e as Error).message));
    }
    this.changed();
  }

  private failed(why: string) {
    this.micError = why;
    this.changed();
  }

  private measure() {
    const c = this.context;
    if (!c || !this.stream) return;
    const track = this.stream.getAudioTracks()[0]?.getSettings() as MediaTrackSettings & { latency?: number };
    this.measured = Math.round(1000 * (c.baseLatency + (c.outputLatency || 0) + (track?.latency ?? 0) + this.voiceDelay));
  }

  /** The voice's news from the audio thread. */
  private heard(data: { midi: number; howl: boolean; level: number; delay: number }) {
    this.level = data.level;
    const was = this.howl;
    const late = this.late;
    this.howl = data.howl;
    this.voiceDelay = data.delay;
    this.measure();
    if (this.sung && this.player.playing) this.sung.heard(this.at() - (this.measured + this.mic.nudgeMs) / 1000, data.midi);
    if (was !== this.howl || late !== this.late) this.changed();
  }

  /** The voice chain takes the settings and the song's key as they are now. */
  private tell() {
    if (this.hear) this.hear.gain.value = this.mic.hearMyself ? 1 : 0;
    const [root = -1, minor = 0] = this.sung?.key() ?? [];
    const { tuneOn, strength, humanize, reverb, gainDb } = this.mic;
    this.voice?.port.postMessage({ type: "settings", tuneOn, strength, humanize, reverb, gainDb, root, minor: !!minor });
  }

  /** Sing's output (where the browser can choose it): the song and the voice together. */
  private async output(id: string | null) {
    const c = this.context as (AudioContext & { setSinkId?: (id: string) => Promise<void> }) | null;
    if (!c?.setSinkId || this.sink === (id ?? "")) return;
    try {
      await c.setSinkId(id ?? "");
      this.sink = id ?? "";
    } catch (e) {
      console.warn(`sing: the output stays: ${(e as Error).message}`);
    }
  }

  // --- the bar ----------------------------------------------------------------------------------

  /** A change to Microphone settings or the bar: kept, and a running Sing takes it at once. */
  set(change: Partial<Mic>) {
    const device = (["input", "channel"] as const).some((k) => k in change && change[k] !== this.mic[k]);
    Object.assign(this.mic, change);
    void this.app.db.put("kv", this.mic, "mic").catch(() => {});
    if (device && this.stage === "singing") void this.startMic();
    else this.tell();
    if ("output" in change) void this.output(this.mic.output);
    this.changed();
  }

  /** The late output's way out: Hear Myself off (an interface then monitors by itself). */
  useMonitor() {
    const own = this.interfaceMic;
    this.set({ hearMyself: false });
    toast(own ? w.monitorToast : w.hearOffToast);
  }

  pickKey(root: number, minor: boolean) {
    const own = this.sung?.pickKey(root, minor);
    if (own?.length && this.song) void this.keep(this.song, { root: own[0], minor: !!own[1], fixed: true });
    this.tell();
    this.changed();
  }

  private setSemis(n: number) {
    this.semis = n;
    this.player.engine.transpose(n);
  }

  transposeBy(d: number) {
    if (!this.sung) return;
    this.setSemis(this.sung.transposeBy(d));
    this.tell();
    this.changed();
  }

  /** Five seconds of your own voice, as Sing would sound. */
  async test() {
    if (this.stage !== "closed") return void toast(w.testBusy);
    this.micError = "";
    this.noMic = false;
    await this.loaded;
    const hear = this.mic.hearMyself;
    this.mic.hearMyself = true;
    await this.startMic();
    this.mic.hearMyself = hear;
    const gen = this.gen;
    if (this.micOn) setTimeout(() => gen === this.gen && this.stage === "closed" && (this.release(), this.changed()), 5000);
    else toast(this.micError || wasm.singSay(false, this.noMic, false, false));
  }

  // --- the take ---------------------------------------------------------------------------------

  async record(on: boolean) {
    if (!on) return this.stopRecording();
    if (this.take || !this.sung || !this.voice || !this.context) return;
    this.recording = true;
    this.unsaved = null;
    this.changed();
    try {
      const { context, song } = await this.player.engine.sing();
      const wasmBytes = await this.modulesFor(context);
      if (!this.recording || this.take) return; // turned off again while it loaded
      const delay = Math.max(0, Math.round(((this.measured + this.mic.nudgeMs) / 1000) * context.sampleRate));
      const playing = this.player.playing;
      const node = new AudioWorkletNode(context, "take", { numberOfInputs: 2, outputChannelCount: [1], channelCount: 2, channelCountMode: "explicit", processorOptions: { wasm: wasmBytes, delay, playing } });
      let done!: () => void;
      const over = new Promise<void>((d) => (done = d));
      const take = { node, pieces: [] as Int16Array[], song, done, over, playing };
      node.port.onmessage = ({ data }) => {
        take.pieces.push(data.pcm);
        if (data.type === "done") take.done();
      };
      song.connect(node, 0, 0);
      this.voice?.connect(node, 0, 1);
      node.connect(context.destination); // silent: only so it's run
      this.take = take;
      document.documentElement.dataset.recording = "on";
    } catch (e) {
      this.recording = false;
      this.changed();
      toast(w.recordFailed((e as Error).message));
    }
  }

  private async stopRecording() {
    const take = this.take;
    this.recording = false;
    if (!take) return this.changed();
    this.take = null;
    delete document.documentElement.dataset.recording;
    const song = this.song!;
    const score = this.sung?.score() ?? 0;
    this.changed();
    take.node.port.postMessage({ type: "finish" });
    await take.over;
    take.song.disconnect(take.node);
    take.node.disconnect();
    if (!take.pieces.some((p) => p.length)) return;
    try {
      const blob = await this.work<Blob>({ type: "encode", pieces: take.pieces, rate: 44100 });
      const s = this.app.library.get(song);
      const d = new Date();
      const two = (n: number) => String(n).padStart(2, "0");
      const stem = wasm.recordingName(s?.credit ?? "", s?.title ?? "", `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}.${two(d.getMinutes())}`);
      const have = new Set((await this.app.db.all<Take>("takes")).map((t) => t.name));
      let name = `${stem}.flac`;
      for (let n = 2; have.has(name); n++) name = `${stem} (${n}).flac`;
      try {
        await this.app.db.add("takes", { name, at: d.getTime(), score, song, blob } satisfies Take);
        toast(w.kept(name));
      } catch (e) {
        if ((e as Error).name !== "QuotaExceededError") throw e;
        this.unsaved = { name, blob };
        this.changed();
      }
    } catch (e) {
      toast(w.recordFailed((e as Error).message));
    }
  }

  private work<T>(message: Record<string, unknown>) {
    if (!this.worker) {
      this.worker = new Worker(new URL("engine/sing-worker.js", base()), { type: "module" });
      this.worker.onmessage = ({ data }) => {
        const job = this.jobs.get(data.id);
        this.jobs.delete(data.id);
        if (data.error) job?.fail(new Error(data.error));
        else job?.done(data.result);
      };
      this.worker.onerror = (e) => {
        for (const job of this.jobs.values()) job.fail(new Error(e.message || "Sing's worker stopped"));
        this.jobs.clear();
        this.worker = null;
      };
    }
    return new Promise<T>((done, fail) => {
      const id = ++this.job;
      this.jobs.set(id, { done, fail });
      this.worker!.postMessage({ id, ...message });
    });
  }
}

let sing: Sing | null = null;
export const singOf = (app: App) => (sing ??= new Sing(app));
