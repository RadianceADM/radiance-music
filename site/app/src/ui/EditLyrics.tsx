// Edit Lyrics, the desktop's editor: each line's start, its words and who sings it; Paste Lyrics, Add
// Line, a new singer, Tap Timing with Enter. Saved in this browser as yours (core's Lyricsfile rules).
import { useEffect, useRef, useState } from "react";
import { toast } from "@ui-sdk/react/toast";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Check, ClipboardPaste, Plus, Timer, Trash2, UserPlus, X } from "lucide-react";
import { useApp } from "../app";
import { wasm, words } from "../core";
import { t } from "../strings";
import { IconButton } from "./common";
import "./edit.css";

interface Row {
  key: number;
  at: number | null;
  text: string;
  singer: string;
}

const stamp = (at: number | null) => (at === null ? "–:––.––" : `${Math.floor(at / 60)}:${(at % 60).toFixed(2).padStart(5, "0")}`);

export default function EditLyrics({ id }: { id: string }) {
  const app = useApp();
  const song = app.library.get(id)!;
  const key = useRef(0);
  const row = (at: number | null, text: string, singer = ""): Row => ({ key: ++key.current, at, text, singer });
  const [rows, setRows] = useState<Row[]>(() => (JSON.parse(wasm.lyricsRows(song.lyrics)) as [number | null, string, string | null][]).map(([at, text, who]) => row(at, text, who ?? "")));
  const [singers, setSingers] = useState(() => [...new Set([...song.artists, ...rows.map((r) => r.singer).filter(Boolean)])]);
  const [singer, setSinger] = useState("");
  const [tap, setTap] = useState(false);
  const [chosen, setChosen] = useState(0);
  const list = useRef<HTMLDivElement>(null);
  const focus = useRef<number | null>(null);
  const close = () => app.set({ dialog: null });
  /** Where the song is, when it's the one playing. */
  const now = () => (app.player.current === id ? app.player.position() : null);
  const set = (i: number, change: Partial<Row>) => setRows((rows) => rows.map((r, n) => (n === i ? { ...r, ...change } : r)));
  const stampRow = (i: number) => {
    const at = now();
    if (at !== null) set(i, { at });
    return at !== null;
  };

  useEffect(() => {
    if (focus.current === null) return;
    list.current?.querySelectorAll<HTMLInputElement>("input.line-text")[focus.current]?.focus();
    focus.current = null;
  });

  const lines = (text: string) => text.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
  const paste = async () => {
    try {
      const pasted = lines(await navigator.clipboard.readText());
      if (pasted.length) setRows(pasted.map((l) => row(null, l)));
    } catch {
      toast(t.noPaste);
    }
  };
  const add = () => {
    const at = rows.length ? Math.min(chosen + 1, rows.length) : 0;
    focus.current = at;
    setRows([...rows.slice(0, at), row(null, ""), ...rows.slice(at)]);
    setChosen(at);
  };
  const newSinger = () => {
    const name = singer.trim();
    if (name && !singers.includes(name)) setSingers([...singers, name]);
    setSinger("");
  };
  const save = async () => {
    const track = JSON.stringify({ source: "archive", id, title: song.title, artist: song.artist, album: song.album, seconds: Math.round(song.seconds) });
    const text = wasm.lyricsSave(JSON.stringify(rows.map((r) => [r.at, r.text, r.singer || null])), track);
    try {
      await app.library.setLyrics(id, text);
      toast(words.lyricsSaved);
      close();
    } catch {
      toast(words.lyricsNotSaved);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog wide-dialog">
        <DialogTitle className="dialog-title">{t.lyricsOf(song.title)}</DialogTitle>
        <div className="edit-tools">
          <button type="button" className="btn small" onClick={() => void paste()}><ClipboardPaste aria-hidden="true" />{t.pasteLyrics}</button>
          <button type="button" className="btn small" onClick={add}><Plus aria-hidden="true" />{t.addLine}</button>
          <span className="singer-add">
            <label className="sr-only" htmlFor="new-singer">{t.addSinger}</label>
            <input id="new-singer" className="input" value={singer} placeholder={t.addSinger} autoComplete="off" enterKeyHint="done" maxLength={80} onChange={(e) => setSinger(e.target.value)} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), newSinger())} />
            <IconButton label={t.addSinger} onClick={newSinger}><UserPlus aria-hidden="true" /></IconButton>
          </span>
          <button type="button" className={`btn small ${tap ? "primary" : ""}`} aria-pressed={tap} onClick={() => setTap(!tap)}><Timer aria-hidden="true" />{t.tapTiming}</button>
        </div>
        <p className="caption dim">{t.editHint}</p>
        <div
          className="edit-rows"
          ref={list}
          onKeyDown={(e) => {
            if (!tap || e.key !== "Enter" || !stampRow(chosen)) return;
            e.preventDefault();
            if (chosen + 1 < rows.length) {
              focus.current = chosen + 1;
              setChosen(chosen + 1);
            }
          }}
        >
          {rows.map((r, i) => (
            <div className={`edit-row ${i === chosen ? "chosen" : ""}`} key={r.key} onFocus={() => setChosen(i)}>
              <button type="button" className="btn small num" aria-label={t.lineTime(i + 1, stamp(r.at))} onClick={() => stampRow(i)}>
                <Timer aria-hidden="true" />
                {stamp(r.at)}
              </button>
              <input
                className="input line-text"
                aria-label={t.lineText(i + 1)}
                placeholder={t.lineWords}
                autoComplete="off"
                enterKeyHint="next"
                value={r.text}
                onChange={(e) => set(i, { text: e.target.value })}
                onPaste={(e) => {
                  const pasted = lines(e.clipboardData.getData("text"));
                  if (pasted.length < 2) return;
                  e.preventDefault();
                  // many lines into one: each gets its own
                  setRows([...rows.slice(0, i), ...pasted.map((l, n) => (n ? row(null, l) : { ...r, text: l })), ...rows.slice(i + 1)]);
                }}
              />
              <select className="input" aria-label={t.lineSinger(i + 1)} value={r.singer} onChange={(e) => set(i, { singer: e.target.value })}>
                <option value="">{t.nobody}</option>
                {singers.map((s) => <option key={s}>{s}</option>)}
              </select>
              <IconButton label={t.removeLine(i + 1)} onClick={() => setRows(rows.filter((_, n) => n !== i))}><Trash2 aria-hidden="true" /></IconButton>
            </div>
          ))}
        </div>
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={close}><X aria-hidden="true" />{t.cancel}</button>
          <button type="button" className="btn primary" onClick={() => void save()}><Check aria-hidden="true" />{t.save}</button>
        </div>
      </DialogContent>
    </Dialog>
  );
}
