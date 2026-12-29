// An AudioWorklet's scope has no TextDecoder, which wasm-bindgen's glue makes as it loads. The
// mixer never passes text back and forth, so these only need to exist. (Imported before the glue.)
if (typeof globalThis.TextDecoder === "undefined") {
  globalThis.TextDecoder = class {
    decode(b) {
      return b ? String.fromCharCode(...b) : "";
    }
  };
}
if (typeof globalThis.TextEncoder === "undefined") {
  globalThis.TextEncoder = class {
    encode(s) {
      return Uint8Array.from(s, (c) => c.charCodeAt(0) & 255);
    }
    encodeInto(s, into) {
      into.set(this.encode(s));
      return { read: s.length, written: s.length };
    }
  };
}
