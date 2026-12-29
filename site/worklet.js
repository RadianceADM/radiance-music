// The two parts in step, in the audio thread: radiance-web's mixer (the apps' gains, loudness and
// limiter) over blocks the page sends a few seconds ahead.
import "./polyfill.js";
import { initSync, wasmMemory, WebMixer } from "./pkg/radiance_web.js";

const BLOCK = 128;

class Parts extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.memory = initSync({ module: options.processorOptions.wasm }).memory;
    this.mixer = new WebMixer(["music", "vocals"], sampleRate, BLOCK);
    this.frames = 0;
    this.playing = false;
    this.ticks = 0;
    this.power = [0, 0]; // each part's, before its slider (the Mixer's meters)
    this.from(0, 0);
    this.port.onmessage = ({ data }) => {
      if (data.type === "load") {
        this.frames = data.frames;
        this.playing = false;
        this.mixer.seeked();
        this.from(0, data.gen);
      } else if (data.type === "seek") {
        this.mixer.seeked();
        this.from(data.frame, data.gen);
      } else if (data.type === "chunk" && data.gen === this.gen) {
        this.queue.push(data);
        this.ahead += data.music.length / 2;
        this.asked = false;
      } else if (data.type === "gains") {
        this.mixer.setGains(Float64Array.from(data.gains));
      } else if (data.type === "playing") {
        this.playing = data.on;
      }
    };
  }

  /** Starts over at `frame`; what was queued is another generation's. */
  from(frame, gen) {
    this.pos = frame;
    this.gen = gen;
    this.queue = [];
    this.at = 0; // frames of queue[0] already played
    this.ahead = 0;
    this.asked = false;
  }

  process(_, outputs) {
    const [left, right] = outputs[0];
    if (++this.ticks % 32 === 0) this.port.postMessage({ type: "at", frame: this.pos, gen: this.gen, power: this.power });
    // ask for more while there are under 3 s queued
    if (this.frames && !this.asked && this.ahead < 3 * sampleRate && this.pos + this.ahead < this.frames) {
      this.asked = true;
      this.port.postMessage({ type: "need", from: this.pos + this.ahead, gen: this.gen });
    }
    if (!this.playing) return true;
    const want = Math.min(BLOCK, this.frames - this.pos);
    if (this.ahead < want) return true; // the page is late: silence, and nothing is skipped
    if (this.mem !== this.memory.buffer) {
      this.mem = this.memory.buffer;
      this.ins = [0, 1].map((i) => new Float32Array(this.mem, this.mixer.inputPtr(i), BLOCK * 2));
      this.out = new Float32Array(this.mem, this.mixer.outPtr(), BLOCK * 2);
    }
    for (let done = 0; done < want; ) {
      const q = this.queue[0];
      const n = Math.min(want - done, q.music.length / 2 - this.at);
      this.ins[0].set(q.music.subarray(this.at * 2, (this.at + n) * 2), done * 2);
      this.ins[1].set(q.vocals.subarray(this.at * 2, (this.at + n) * 2), done * 2);
      done += n;
      this.at += n;
      if (this.at === q.music.length / 2) {
        this.queue.shift();
        this.at = 0;
      }
    }
    for (let p = 0; p < 2; p++) {
      let sum = 0;
      for (let i = 0; i < want * 2; i++) sum += this.ins[p][i] * this.ins[p][i];
      this.power[p] = sum / (want * 2);
    }
    this.mixer.process(want);
    for (let i = 0; i < want; i++) {
      left[i] = this.out[2 * i];
      right[i] = this.out[2 * i + 1];
    }
    this.pos += want;
    this.ahead -= want;
    if (this.pos >= this.frames) {
      this.playing = false;
      this.port.postMessage({ type: "ended" });
    }
    return true;
  }
}

registerProcessor("parts", Parts);
