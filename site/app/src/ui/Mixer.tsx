// The Mixer (the desktop's card at the bottom of the sidebar): Song / No vocals / Vocals only, the
// split, each part's slider, then low cut, high cut and reverb.
import { lazy, Suspense } from "react";
import { ChevronDown, ChevronUp, RotateCcw } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";
import { IconButton } from "./common";

const MixerBody = lazy(() => import("./MixerBody"));

export function SplitProgress() {
  const app = useApp();
  const p = app.player.progress;
  if (!p) return null;
  const known = Number.isFinite(p.done);
  const pct = known ? Math.round(p.done * 100) : 0;
  const text = p.stage === "loading" ? t.loadingModels(pct) : t.splittingPct(pct);
  return (
    <div className="progress-line">
      <progress aria-label={text} max={1} value={known ? p.done : undefined} />
      <span className="caption dim">{text}</span>
      {document.documentElement.dataset.splitter === "single" && <span className="caption dim">{t.splitSingle}</span>}
    </div>
  );
}

export function Mixer({ open: forced }: { open?: boolean }) {
  const app = useApp();
  const { player } = app;
  const open = forced ?? app.ui.mixerOpen;
  const id = player.current;
  const split = !!id && player.split.has(id);
  const sub = split ? t.mixerSplit : t.mixerWhole;
  return (
    <section className="mixer" aria-label={t.mixer}>
      <div className="mixer-head">
        <button type="button" className="mixer-title" aria-expanded={open} onClick={() => app.set({ mixerOpen: !open })} disabled={forced !== undefined}>
          <span>
            <strong>{t.mixer}</strong>
            <span className="caption dim">{sub}</span>
          </span>
        </button>
        <IconButton label={t.reset} onClick={() => player.reset()}>
          <RotateCcw aria-hidden="true" />
        </IconButton>
        {forced === undefined && (
          <IconButton label={open ? t.closeMixer : t.openMixer} aria-expanded={open} onClick={() => app.set({ mixerOpen: !open })}>
            {open ? <ChevronDown aria-hidden="true" /> : <ChevronUp aria-hidden="true" />}
          </IconButton>
        )}
      </div>
      {open && (
        <Suspense>
          <MixerBody />
        </Suspense>
      )}
    </section>
  );
}
