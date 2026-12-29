// Karaoke Recordings, the desktop's dialog: play, save to a file, delete. Kept in this browser.
import "./sing.css";
import { useEffect, useRef, useState } from "react";
import { AlertDialog, AlertDialogBackdrop, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from "@ui-sdk/react/alert-dialog";
import { Disc, Play, Save, Square, Trash2, X } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";
import { Empty, IconButton } from "../ui/common";
import { Frame } from "../ui/Dialogs";
import type { Take } from "./controller";
import { save } from "./save";
import { w } from "./words";

export default function Recordings() {
  const app = useApp();
  const [takes, setTakes] = useState<Take[]>();
  const [playing, setPlaying] = useState<number | null>(null);
  const [doomed, setDoomed] = useState<Take | null>(null);
  const player = useRef<{ audio: HTMLAudioElement; url: string } | null>(null);
  const load = () => void app.db.all<Take>("takes").then((all) => setTakes(all.reverse()));
  const stop = () => {
    player.current?.audio.pause();
    if (player.current) URL.revokeObjectURL(player.current.url);
    player.current = null;
    setPlaying(null);
  };
  useEffect(() => {
    load();
    return stop;
  }, []);
  const play = (take: Take) => {
    stop();
    app.player.pause();
    const url = URL.createObjectURL(take.blob);
    const audio = new Audio(url);
    audio.onended = stop;
    player.current = { audio, url };
    setPlaying(take.n!);
    void audio.play();
  };
  return (
    <Frame app={app} title={w.recordings}>
      <p className="caption dim">{w.recordingsHint}</p>
      {takes?.length === 0 && (
        <Empty icon={<Disc />} title={w.noRecordings}>
          <p className="caption">{w.noRecordingsHint}</p>
        </Empty>
      )}
      {takes?.map((take) => (
        <div className="take" key={take.n}>
          <span className="row-words">
            <span className="row-title">{take.name}</span>
            <span className="row-sub">{w.score(take.score)} · {new Date(take.at).toLocaleDateString()}</span>
          </span>
          <IconButton label={playing === take.n ? w.stop(take.name) : w.play(take.name)} aria-pressed={playing === take.n} onClick={() => (playing === take.n ? stop() : play(take))}>
            {playing === take.n ? <Square aria-hidden="true" /> : <Play aria-hidden="true" />}
          </IconButton>
          <IconButton label={w.save(take.name)} onClick={() => save(take.blob, take.name)}><Save aria-hidden="true" /></IconButton>
          <IconButton label={w.delete(take.name)} onClick={() => setDoomed(take)}><Trash2 aria-hidden="true" /></IconButton>
        </div>
      ))}
      <AlertDialog open={!!doomed} onOpenChange={(open) => !open && setDoomed(null)}>
        <AlertDialogBackdrop className="backdrop" />
        <AlertDialogContent className="dialog">
          <AlertDialogTitle className="dialog-title">{w.deleteTitle}</AlertDialogTitle>
          <AlertDialogDescription>{w.deleteBody}</AlertDialogDescription>
          <div className="dialog-actions">
            <AlertDialogClose className="btn"><X aria-hidden="true" />{t.cancel}</AlertDialogClose>
            <button
              type="button"
              className="btn primary"
              onClick={() => {
                const take = doomed!;
                setDoomed(null);
                if (playing === take.n) stop();
                void app.db.delete("takes", take.n!).then(load);
              }}
            >
              <Trash2 aria-hidden="true" />
              {t.delete}
            </button>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </Frame>
  );
}
