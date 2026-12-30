import { lazy, useEffect, useState } from "react";
import { Licence } from "./Licence";
import { ABOUT_PAGES, PageLink } from "./pages";
import { freeSong } from "../free/songs";
import { AlertDialog, AlertDialogClose, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from "@ui-sdk/react/alert-dialog";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Check, HardDrive, PenLine, ShieldCheck, Trash2, X } from "lucide-react";
import { useApp, type App } from "../app";
import { wasm, words } from "../core";
import { bytes, clock, t } from "../strings";

const EditLyrics = lazy(() => import("./EditLyrics"));
const MicDialog = lazy(() => import("../sing/MicDialog"));
const Recordings = lazy(() => import("../sing/Recordings"));

export function Frame({ app, title, children }: { app: App; title: string; children: React.ReactNode }) {
  return (
    <Dialog open onOpenChange={(open) => !open && app.set({ dialog: null })}>
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog">
        <DialogTitle className="dialog-title">{title}</DialogTitle>
        {children}
        <div className="dialog-actions">
          <button type="button" className="btn" onClick={() => app.set({ dialog: null })}>
            <X aria-hidden="true" />
            {t.close}
          </button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function Name({ app, dialog }: { app: App; dialog: Extract<App["ui"]["dialog"], { kind: "name" }> }) {
  const [name, setName] = useState(dialog!.start);
  return (
    <Dialog open onOpenChange={(open) => !open && app.set({ dialog: null })}>
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog" initialFocus="#name">
        <DialogTitle className="dialog-title">{dialog!.title}</DialogTitle>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (!name.trim()) return;
            app.set({ dialog: null });
            dialog!.done(name);
          }}
        >
          <label htmlFor="name" className="sr-only">{words.playlistNameHint}</label>
          <input id="name" className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder={words.playlistNameHint} autoComplete="off" enterKeyHint="done" maxLength={100} required />
          <div className="dialog-actions">
            <button type="button" className="btn" onClick={() => app.set({ dialog: null })}>
              <X aria-hidden="true" />
              {t.cancel}
            </button>
            <button type="submit" className="btn primary">
              <Check aria-hidden="true" />
              {dialog!.action}
            </button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function Storage({ app }: { app: App }) {
  const [estimate, setEstimate] = useState<{ usage?: number; quota?: number }>({});
  const [kept, setKept] = useState<boolean>();
  useEffect(() => {
    void navigator.storage.estimate?.().then(setEstimate);
    void navigator.storage.persisted?.().then(setKept);
  }, [app.library.version]);
  return (
    <Frame app={app} title={t.storage}>
      <p><HardDrive aria-hidden="true" className="inline" /> {t.librarySize(app.library.count(), bytes(app.library.bytes()))}</p>
      {estimate.usage !== undefined && estimate.quota !== undefined && (
        <>
          <progress aria-label={t.storage} max={estimate.quota} value={estimate.usage} />
          <p className="caption dim">{t.used(bytes(estimate.usage), bytes(estimate.quota))}</p>
        </>
      )}
      <p className="caption dim">{t.stays}</p>
      {kept !== undefined && <p className="caption dim">{kept ? t.persisted : t.notPersisted}</p>}
      {kept === false && (
        <button type="button" className="btn" onClick={() => void navigator.storage.persist().then(setKept)}>
          <ShieldCheck aria-hidden="true" />
          {t.keep}
        </button>
      )}
      <button
        type="button"
        className="btn danger"
        onClick={async () => {
          if (await app.confirm(t.removeAllTitle, t.removeAllBody, t.removeAll)) await app.player.forgetAll();
        }}
      >
        <Trash2 aria-hidden="true" />
        {t.removeAll}
      </button>
    </Frame>
  );
}

export function Dialogs() {
  const app = useApp();
  const d = app.ui.dialog;
  if (!d) return null;
  if (d.kind === "confirm") {
    return (
      <AlertDialog open onOpenChange={(open, details) => !open && d.done(details.returnValue === "confirm")}>
        <AlertDialogContent className="dialog">
          <AlertDialogTitle className="dialog-title">{d.title}</AlertDialogTitle>
          <AlertDialogDescription>{d.body}</AlertDialogDescription>
          <div className="dialog-actions">
            <AlertDialogClose className="btn">
              <X aria-hidden="true" />
              {t.cancel}
            </AlertDialogClose>
            <AlertDialogClose value="confirm" className="btn primary">
              <Check aria-hidden="true" />
              {d.action}
            </AlertDialogClose>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    );
  }
  if (d.kind === "name") return <Name app={app} dialog={d} />;
  if (d.kind === "editLyrics") return <EditLyrics id={d.id} />;
  if (d.kind === "mic") return <MicDialog />;
  if (d.kind === "recordings") return <Recordings />;
  if (d.kind === "storage") return <Storage app={app} />;
  if (d.kind === "about") {
    return (
      <Frame app={app} title={t.about}>
        <p>{t.aboutBody}</p>
        <p className="caption dim">{t.stays}</p>
        <nav className="about-pages" aria-label={t.aboutPages}>
          {ABOUT_PAGES.map(([page, label, Icon]) => (
            <PageLink key={page} page={page} className="btn small">
              <Icon aria-hidden="true" />
              {label}
            </PageLink>
          ))}
        </nav>
      </Frame>
    );
  }
  if (d.kind === "shortcuts") {
    return (
      <Frame app={app} title={t.shortcuts}>
        <dl className="info">
          {t.shortcutList.map(([key, what]) => (
            <div key={key}><dt>{key}</dt><dd>{what}</dd></div>
          ))}
        </dl>
      </Frame>
    );
  }
  const s = app.library.get(d.id);
  if (!s) return null;
  if (d.kind === "lyrics") {
    const l = new wasm.WebLyrics(s.lyrics, "auto");
    const text = l.plain() ?? l.lines().map(([line]) => line).join("\n");
    return (
      <Frame app={app} title={s.title}>
        <p className="dialog-lyrics">{text || t.noLyrics}</p>
        <button type="button" className="btn" onClick={() => app.set({ dialog: { kind: "editLyrics", id: s.id } })}>
          <PenLine aria-hidden="true" />
          {t.edit}
        </button>
      </Frame>
    );
  }
  const info = [
    [t.info.title, s.title], [t.info.artist, s.credit], [t.info.album, s.album], [t.info.genre, s.genres.join(", ")], [t.info.length, clock(s.seconds)],
    [t.info.format, s.format], [t.info.size, bytes(s.size)], [t.info.file, s.file], [t.info.plays, String(s.plays)],
  ].filter(([, v]) => v);
  return (
    <Frame app={app} title={t.trackInfo}>
      <dl className="info">
        {info.map(([k, v]) => (
          <div key={k}><dt>{k}</dt><dd>{v}</dd></div>
        ))}
        {freeSong(s.id) && (
          <div><dt>{t.licence}</dt><dd className="free-links"><Licence id={s.id} source /></dd></div>
        )}
      </dl>
    </Frame>
  );
}
