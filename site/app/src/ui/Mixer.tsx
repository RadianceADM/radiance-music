// The Mixer (the desktop's card at the bottom of the sidebar): Song / No vocals / Vocals only, the
// split, each part's slider, then low cut, high cut and reverb.
import { useEffect, useState } from "react";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { ChevronDown, ChevronUp, Mic, MicOff, Music, RotateCcw, Scissors, X } from "lucide-react";
import { useApp } from "../app";
import { say, wasm, words } from "../core";
import type { Voice } from "../player";
import { t } from "../strings";
import { IconButton, Range } from "./common";

// the desktop's sliders: off at the left, the frequencies on a log scale
const LOW = [20, 500];
const HIGH = [1500, 20000];
const lowAt = (v: number) => Math.round(LOW[0] * (LOW[1] / LOW[0]) ** v);
const highAt = (v: number) => Math.round(HIGH[1] * (HIGH[0] / HIGH[1]) ** v);
const hz = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(1)} kHz` : `${v} Hz`);

function Meter({ part }: { part: number }) {
  const app = useApp();
  const [power, setPower] = useState<number>();
  useEffect(() => {
    if (!app.player.playing) return setPower(undefined);
    const timer = setInterval(() => setPower(app.player.powers()?.[part]), 250);
    return () => clearInterval(timer);
  }, [app.player.playing, part]);
  return (
    <span className="meter" title={wasm.meterTip(["music", "vocals"][part], power)} aria-hidden="true">
      <span style={{ transform: `scaleX(${power === undefined ? 0 : wasm.meterValue(power)})` }} />
    </span>
  );
}

function SplitLine() {
  const app = useApp();
  const { player } = app;
  const id = player.current;
  if (!id) return null;
  const split = player.split.has(id);
  const place = player.splitQueue.place(id);
  const forVoice = wasm.shownVoice(player.voice, split, place !== undefined)[1];
  if (place === undefined) {
    return split ? null : (
      <>
        <button type="button" className="btn" title={t.splitTip} onClick={() => void player.requestSplit(id, true, true)}>
          <Scissors aria-hidden="true" />
          {t.splitThis}
        </button>
        {player.voice !== "song" && <p className="caption" role="status">{words.fullUntilSplit}</p>}
      </>
    );
  }
  const p = player.progress;
  const line = forVoice ? say("splittingFor", forVoice) : place === 0 ? words.splittingTwo : say("splitWaiting", "", place);
  return (
    <div className="split-line">
      <div className="split-words">
        <span className="spinner small" aria-hidden="true" />
        <span className="caption" role="status">{line}</span>
        <button type="button" className="btn small" aria-label={t.cancelSplit(app.library.get(id)?.title ?? "")} onClick={() => (forVoice ? player.voiceOff() : player.cancelSplit(id))}>
          <X aria-hidden="true" />
          {forVoice ? t.turnOff : t.cancel}
        </button>
      </div>
      {place === 0 && p && <SplitProgress />}
      {player.playing && <p className="caption dim">{words.fullUntilSplit}</p>}
    </div>
  );
}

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
  const shown = wasm.shownVoice(player.voice, !id || split, !!id && player.splitQueue.place(id) !== undefined)[0];
  const gains = player.gains();
  const fx = player.settings.fx;
  const at = [Math.log(fx.lowCut / LOW[0]) / Math.log(LOW[1] / LOW[0]), Math.log(fx.highCut / HIGH[1]) / Math.log(HIGH[0] / HIGH[1]), fx.reverb / 100];
  const tips = [
    fx.lowCut <= 20.5 ? `${t.lowCut}: ${t.off}` : `${t.lowCut}: ${hz(fx.lowCut)}`,
    fx.highCut >= 19999.5 ? `${t.highCut}: ${t.off}` : `${t.highCut}: ${hz(fx.highCut)}`,
    fx.reverb < 0.5 ? `${t.reverb}: ${t.off}` : `${t.reverb}: ${Math.round(fx.reverb)} %`,
  ];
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
        <div className="mixer-body">
          <SegmentedControl className="voices" aria-label={t.mixer} value={shown} onValueChange={(v) => player.setVoice(v as Voice)}>
            {(
              [
                ["song", t.songVoice, Music],
                ["novocals", t.noVocals, MicOff],
                ["vocals", t.vocalsOnly, Mic],
              ] as const
            ).map(([value, label, Icon]) => (
              <SegmentedControlItem key={value} value={value} className="voice" data-voice={value}>
                <Icon aria-hidden="true" />
                <span>{label}</span>
              </SegmentedControlItem>
            ))}
          </SegmentedControl>
          <SplitLine />
          {split &&
            [t.music, t.vocals].map((name, i) => (
              <div className="mix-row" key={name}>
                <span className="caption">{name}</span>
                <Meter part={i} />
                <Range label={name} value={Math.round(gains[i] * 100)} max={100} step={5} valueText={`${Math.round(gains[i] * 100)}%`} onChange={(v) => player.setGain(i, v / 100)} />
              </div>
            ))}
          {[t.lowCut, t.highCut, t.reverb].map((name, i) => (
            <div className="mix-row fx" key={name} title={tips[i]}>
              <span className="caption">{name}</span>
              <Range
                label={name}
                value={Math.min(1, Math.max(0, at[i]))}
                max={1}
                step={0.02}
                valueText={tips[i]}
                onChange={(v) => player.setFx(i === 0 ? { lowCut: lowAt(v) } : i === 1 ? { highCut: highAt(v) } : { reverb: Math.round(v * 100) })}
              />
            </div>
          ))}
        </div>
      )}
    </section>
  );
}
