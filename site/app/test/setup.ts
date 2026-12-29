// The real core (the WASM build.sh made) and an IndexedDB in memory.
import "fake-indexeddb/auto";
import fs from "node:fs";
import path from "node:path";
import { wasm, ready } from "../src/core";

wasm.initSync({ module: fs.readFileSync(path.join(import.meta.dirname, "../../pkg/radiance_web_bg.wasm")) });
ready();
