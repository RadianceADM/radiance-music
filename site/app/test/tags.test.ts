import { describe, expect, it } from "vitest";
import { fromName, lyricsOf, readTags } from "../src/tags";

/** An ID3v2.3 tag with these text frames, then nothing. */
function mp3(frames: Record<string, string>) {
  const body = Object.entries(frames).map(([id, text]) => {
    const data = Buffer.concat([Buffer.from([0]), Buffer.from(text, "latin1")]);
    const head = Buffer.alloc(10);
    head.write(id, 0);
    head.writeUInt32BE(data.length, 4);
    return Buffer.concat([head, data]);
  });
  const all = Buffer.concat(body);
  const size = [21, 14, 7, 0].map((s) => (all.length >> s) & 0x7f);
  return new File([Buffer.concat([Buffer.from("ID3"), Buffer.from([3, 0, 0, ...size]), all])], "x.mp3", { type: "audio/mpeg" });
}

describe("tags", () => {
  it("reads title, artist, album, genre and track", async () => {
    const t = await readTags(mp3({ TIT2: "Blue Hour", TPE1: "Test Tones", TALB: "First Light", TCON: "Ambient", TRCK: "2/9" }));
    expect(t).toMatchObject({ title: "Blue Hour", artist: "Test Tones", album: "First Light", genres: ["Ambient"], track: 2, format: "MP3" });
  });
  it("falls back to the file's name", async () => {
    expect(fromName("Sine_Waves - Cedar Road.flac")).toEqual({ artist: "Sine Waves", title: "Cedar Road" });
    expect(fromName("song.mp3")).toEqual({ artist: "", title: "song" });
    expect(await readTags(new File(["nothing"], "A - B.mp3"))).toMatchObject({ artist: "A", title: "B" });
  });
  it("turns timed lyrics into LRC, else keeps the text", () => {
    expect(lyricsOf([{ syncText: [{ text: " one ", timestamp: 1500 }, { text: "two", timestamp: 61000 }], timeStampFormat: 2 }])).toBe("[00:01.50]one\n[01:01.00]two");
    expect(lyricsOf([{ text: " plain words " }])).toBe("plain words");
    expect(lyricsOf(undefined)).toBe("");
  });
});
