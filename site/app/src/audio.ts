// The sound. A song plays from its file (an <audio>, at once); once it's split and a slider is down,
// the two parts play instead (radiance-web's mixer in an AudioWorklet) while the file runs on
// silently, so media keys and the lock screen keep their hold. Both go through the effects and volume.

const RATE = 44100;

export interface Parts {
  frames: number;
  music: Blob;
  vocals: Blob;
}

export interface Fx {
  lowCut: number;
  highCut: number;
  reverb: number;
}
export const FX_OFF: Fx = { lowCut: 20, highCut: 20000, reverb: 0 };

export interface Engine {
  load(file: Blob, at: number): Promise<void>;
  unload(): void;
  play(): Promise<void>;
  pause(): void;
  readonly playing: boolean;
  seek(seconds: number): void;
  position(): number;
  setParts(parts: Parts | null): void;
  /** The parts' gains; `full`: all the way up, so the file itself plays. */
  mix(gains: number[], full: boolean): void;
  setVolume(volume: number): void;
  setFx(fx: Fx): void;
  powers(): number[] | null;
  /** What Sing plugs into: the one context, and the song as it's heard (after transpose and effects). */
  sing(): Promise<{ context: AudioContext; song: AudioNode }>;
  /** Sing's transpose, in semitones (0: the song as it is). */
  transpose(semis: number): void;
  onEnded: () => void;
  onChange: () => void;
}

const floats = async (file: Blob, from: number, frames: number) => {
  const pcm = new Int16Array(await file.slice(from * 4, (from + frames) * 4).arrayBuffer());
  return Float32Array.from(pcm, (v) => v / 32767);
};

interface Graph {
  context: AudioContext;
  file: GainNode;
  parts: AudioWorkletNode;
  partsGain: GainNode;
  effects: AudioWorkletNode;
  volume: GainNode;
}

export class WebEngine implements Engine {
  onEnded = () => {};
  onChange = () => {};
  private el = new Audio();
  private url = "";
  private graph: Promise<Graph> | null = null;
  private node: Graph | null = null;
  private parts: Parts | null = null;
  private inParts = false;
  private gains = [1, 1];
  private full = true;
  private volume = 1;
  private fx = FX_OFF;
  private gen = 0;
  private at = { frame: 0, time: 0 };
  private power: number[] | null = null;
  private wanted = false;
  private semis = 0;

  constructor(private base: URL) {
    this.el.preload = "auto";
    this.el.onended = () => {
      if (this.inParts) return;
      this.wanted = false;
      this.onEnded();
    };
    // paused from outside (headphones out, the system): the parts follow
    this.el.onpause = () => {
      if (this.wanted && !this.el.ended && this.el.src) this.pause();
    };
  }

  get playing() {
    return this.wanted;
  }

  private open() {
    return (this.graph ??= (async () => {
      const context = new AudioContext({ sampleRate: RATE });
      await context.audioWorklet.addModule(new URL("app-worklet.js", this.base));
      const wasm = await (await fetch(new URL("pkg/radiance_web_bg.wasm", this.base))).arrayBuffer();
      const make = (name: string, inputs: number) => new AudioWorkletNode(context, name, { numberOfInputs: inputs, outputChannelCount: [2], channelCount: 2, channelCountMode: "explicit", processorOptions: { wasm } });
      const parts = make("parts", 0);
      const effects = make("effects", 1);
      const file = context.createGain();
      const partsGain = context.createGain();
      const volume = context.createGain();
      context.createMediaElementSource(this.el).connect(file);
      parts.connect(partsGain);
      file.connect(effects);
      partsGain.connect(effects);
      effects.connect(volume);
      volume.connect(context.destination);
      parts.port.onmessage = ({ data }) => this.heard(data);
      partsGain.gain.value = 0;
      volume.gain.value = this.volume;
      effects.port.postMessage(this.fx);
      effects.port.postMessage({ semis: this.semis });
      this.node = { context, file, parts, partsGain, effects, volume };
      return this.node;
    })().catch((e) => {
      this.graph = null;
      throw e;
    }));
  }

  private async heard(data: { type: string; gen: number; from: number; frame: number; power: number[] }) {
    const song = this.parts;
    const node = this.node!;
    if (!song || data.gen !== this.gen) return;
    if (data.type === "need") {
      const [music, vocals] = await Promise.all([song.music, song.vocals].map((p) => floats(p, data.from, RATE)));
      if (data.gen === this.gen) node.parts.port.postMessage({ type: "chunk", gen: data.gen, music, vocals }, [music.buffer, vocals.buffer]);
    } else if (data.type === "at") {
      this.at = { frame: data.frame, time: node.context.currentTime };
      this.power = data.power;
    } else if (data.type === "ended" && this.inParts) {
      this.pause();
      this.onEnded();
    }
  }

  async load(file: Blob, at: number) {
    this.pause();
    this.setParts(null);
    URL.revokeObjectURL(this.url);
    this.url = URL.createObjectURL(file);
    this.el.src = this.url;
    if (at > 0) this.el.currentTime = at;
  }

  unload() {
    this.pause();
    this.setParts(null);
    URL.revokeObjectURL(this.url);
    this.url = "";
    this.el.removeAttribute("src");
    this.el.load();
  }

  async play() {
    if (!this.url) return;
    this.wanted = true;
    this.onChange();
    try {
      const node = await this.open();
      await node.context.resume();
      if (!this.wanted) return;
      await this.el.play();
      if (this.inParts) node.parts.port.postMessage({ type: "playing", on: true });
    } catch (e) {
      if ((e as Error).name === "AbortError") return; // another song was loaded meanwhile
      this.wanted = false;
      this.onChange();
      throw e;
    }
  }

  pause() {
    const was = this.wanted;
    this.wanted = false;
    if (!this.el.paused) this.el.pause();
    if (this.node) {
      this.at = { frame: this.position() * RATE, time: this.node.context.currentTime };
      this.node.parts.port.postMessage({ type: "playing", on: false });
    }
    if (was) this.onChange();
  }

  seek(seconds: number) {
    this.el.currentTime = seconds;
    if (this.inParts) this.seekParts(seconds);
    this.onChange();
  }

  private seekParts(seconds: number) {
    const frame = Math.max(0, Math.round(seconds * RATE));
    this.at = { frame, time: this.node!.context.currentTime };
    this.node!.parts.port.postMessage({ type: "seek", frame, gen: ++this.gen });
  }

  position() {
    if (!this.inParts || !this.node) return this.el.currentTime;
    const since = this.wanted ? Math.min(0.2, this.node.context.currentTime - this.at.time) : 0;
    return this.at.frame / RATE + since;
  }

  setParts(parts: Parts | null) {
    if (this.parts === parts) return;
    this.switch(false);
    this.parts = parts;
    this.power = null;
    if (parts && this.node) this.node.parts.port.postMessage({ type: "load", frames: parts.frames, gen: ++this.gen });
    this.apply();
  }

  mix(gains: number[], full: boolean) {
    this.gains = gains;
    this.full = full;
    this.apply();
  }

  private apply() {
    const want = !!this.parts && !this.full;
    if (want && !this.node) {
      this.open().then((node) => {
        if (this.parts) node.parts.port.postMessage({ type: "load", frames: this.parts.frames, gen: ++this.gen });
        this.apply();
      }, () => {});
      return;
    }
    this.node?.parts.port.postMessage({ type: "gains", gains: this.gains });
    this.switch(want);
  }

  /** Over to the parts, or back to the file, from where the other got to. */
  private switch(toParts: boolean) {
    const node = this.node;
    if (!node || toParts === this.inParts) return;
    const at = this.position();
    this.inParts = toParts;
    this.el.loop = toParts; // silent under the parts: it must not end before they do
    const now = node.context.currentTime;
    node.file.gain.setTargetAtTime(toParts ? 0 : 1, now, 0.03);
    node.partsGain.gain.setTargetAtTime(toParts ? 1 : 0, now, 0.03);
    if (toParts) {
      this.seekParts(at);
      node.parts.port.postMessage({ type: "playing", on: this.wanted });
    } else {
      node.parts.port.postMessage({ type: "playing", on: false });
      this.el.currentTime = at;
      this.power = null;
    }
    document.documentElement.dataset.heard = toParts ? "parts" : "file";
  }

  setVolume(volume: number) {
    this.volume = volume;
    if (this.node) this.node.volume.gain.value = volume;
    else this.el.volume = 1;
  }

  setFx(fx: Fx) {
    this.fx = fx;
    this.node?.effects.port.postMessage(fx);
  }

  async sing() {
    const node = await this.open();
    await node.context.resume();
    return { context: node.context, song: node.effects };
  }

  transpose(semis: number) {
    this.semis = semis;
    this.node?.effects.port.postMessage({ semis });
  }

  powers() {
    return this.inParts && this.wanted ? this.power : null;
  }
}
