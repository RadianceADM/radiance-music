// The player's audio thread: the two parts (the stage 1 mixer) and the Mixer's effects, core's own.
import "./polyfill.js";
import { initSync, WebFx } from "./pkg/radiance_web.js";
import "./worklet.js";

const BLOCK = 128;

class Effects extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.memory = initSync({ module: options.processorOptions.wasm }).memory;
    this.fx = new WebFx(sampleRate, BLOCK);
    this.shaped = false;
    this.semis = 0;
    this.port.onmessage = ({ data }) => {
      if ("semis" in data) this.fx.transpose((this.semis = data.semis)); // Sing's
      else {
        this.fx.set(data.lowCut, data.highCut, data.reverb);
        this.shaped = data.lowCut > 20.5 || data.highCut < 19999.5 || data.reverb >= 0.5;
      }
    };
  }

  process(inputs, outputs) {
    const [left, right] = outputs[0];
    const [inLeft, inRight = inLeft] = inputs[0];
    if (!this.shaped && !this.semis) {
      if (inLeft) {
        left.set(inLeft);
        right.set(inRight);
      }
      return true;
    }
    const at = this.fx.ptr();
    const block = new Float32Array(this.memory.buffer, at, BLOCK * 2);
    for (let i = 0; i < BLOCK; i++) {
      block[2 * i] = inLeft ? inLeft[i] : 0; // a room rings on into silence
      block[2 * i + 1] = inRight ? inRight[i] : 0;
    }
    this.fx.process();
    const out = new Float32Array(this.memory.buffer, at, BLOCK * 2);
    for (let i = 0; i < BLOCK; i++) {
      left[i] = out[2 * i];
      right[i] = out[2 * i + 1];
    }
    return true;
  }
}

registerProcessor("effects", Effects);
