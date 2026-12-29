// Sing's audio thread: the mic through the apps' own voice chain (core's VoiceChain, via
// radiance-web), and the take, your voice with the song as you heard it (lined up in Rust).
import "./polyfill.js";
import { initSync, WebTake, WebVoice } from "./pkg/radiance_web.js";

const BLOCK = 128;

class Voice extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.memory = initSync({ module: options.processorOptions.wasm }).memory;
    this.voice = new WebVoice(sampleRate, BLOCK);
    this.channel = 0;
    this.since = 0;
    this.level = 0;
    this.howl = false;
    this.done = false;
    this.port.onmessage = ({ data }) => {
      if (data.type === "settings") this.voice.set(data.tuneOn, data.strength, data.humanize, data.reverb, data.gainDb, data.root, data.minor);
      else if (data.type === "channel") this.channel = data.channel;
      else if (data.type === "stop") this.done = true;
    };
  }

  process(inputs, outputs) {
    if (this.done) return false;
    const input = inputs[0];
    const out = outputs[0][0];
    const mono = input[this.channel] ?? input[0];
    const block = new Float32Array(this.memory.buffer, this.voice.ptr(), BLOCK);
    if (mono) block.set(mono);
    else block.fill(0);
    const midi = this.voice.process();
    const sung = new Float32Array(this.memory.buffer, this.voice.ptr(), BLOCK);
    out.set(sung);
    let peak = 0;
    for (let i = 0; i < BLOCK; i++) peak = Math.max(peak, Math.abs(sung[i]));
    this.level = Math.max(this.level, peak);
    // your pitch and level about every 20 ms; the howl guard's news at once
    const howl = this.voice.howling();
    this.since += BLOCK;
    if (this.since >= sampleRate / 50 || howl !== this.howl) {
      this.port.postMessage({ midi, howl, level: Math.min(1, this.level), delay: this.voice.delay() });
      this.since = 0;
      this.level = 0;
      this.howl = howl;
    }
    return true;
  }
}

class Take extends AudioWorkletProcessor {
  constructor(options) {
    super();
    initSync({ module: options.processorOptions.wasm });
    this.take = new WebTake(options.processorOptions.delay);
    this.song = new Float32Array(BLOCK * 2);
    this.silence = new Float32Array(BLOCK);
    this.playing = options.processorOptions.playing;
    this.ticks = 0;
    this.done = false;
    this.port.onmessage = ({ data }) => {
      if (data.type === "playing") this.playing = data.on;
      else if (data.type === "finish") {
        this.done = true;
        const pcm = this.take.finish();
        this.port.postMessage({ type: "done", pcm }, [pcm.buffer]);
      }
    };
  }

  process(inputs) {
    if (this.done) return false;
    if (!this.playing) return true; // paused: nothing is written
    const [left, right = left] = inputs[0];
    for (let i = 0; i < BLOCK; i++) {
      this.song[2 * i] = left ? left[i] : 0;
      this.song[2 * i + 1] = right ? right[i] : 0;
    }
    this.take.push(this.song, inputs[1][0] ?? this.silence);
    if (++this.ticks % 172 === 0) {
      const pcm = this.take.drain();
      this.port.postMessage({ type: "pcm", pcm }, [pcm.buffer]);
    }
    return true;
  }
}

registerProcessor("voice", Voice);
registerProcessor("take", Take);
