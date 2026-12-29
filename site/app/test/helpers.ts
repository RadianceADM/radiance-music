import { Db } from "../src/db";
import { Library, type Probe } from "../src/library";

let n = 0;
export const probe: Probe = { seconds: async (f) => (f.name.startsWith("broken") ? NaN : 120), thumb: async () => null };

export async function fresh() {
  const db = await Db.open(`test-${++n}`);
  let clock = 1000;
  const library = new Library(db, probe, () => ++clock);
  await library.load();
  return { db, library };
}

/** A file with no tags: its name is all there is. */
export const file = (name: string, body = name) => new File([body], name, { type: "audio/mpeg" });
