// Sing, the desktop's page: the line being sung and the next, the pitch lane, your mic's level, and
// the bar (key, transpose, auto-tune, reverb, guide voice, mic level, Hear Myself, Record). After a
// song sung to its end, its score.
import "./sing.css";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/react/popover";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { AudioLines, BookOpen, Check, ChevronLeft, Disc, Headphones, KeyRound, Mic, Minus, Plus, RotateCw, Save, Scissors, Settings2, Speaker, Square, UserRound, Volume2, Waves, HeadphoneOff } from "lucide-react";
import { useApp } from "../app";
import { wasm } from "../core";
import { t } from "../strings";
import { Empty, IconButton, Range, useMedia } from "../ui/common";
import { PageLink } from "../ui/pages";
import { SplitProgress } from "../ui/Mixer";
import { save } from "./save";
import { useSing } from "./useSing";
import { w } from "./words";

/** The line being sung and the next: the person's own lyrics, lit as they're sung. */
function Lines({ id }: { id: string }) {
  const app = useApp();
  const text = app.library.get(id)?.lyrics ?? "";
  const lyrics = useMemo(() => {
    const l = new wasm.WebLyrics(text, "auto");
    return { l, lines: l.lines() };
  }, [text]);
  const [light, setLight] = useState<[number, number]>([-1, 0]);
  useEffect(() => {
    let frame = 0;
    let at = 0;
    const follow = (now: number) => {
      frame = requestAnimationFrame(follow);
      if (now - at < 66) return;
      at = now;
      const [[line, sung] = [-1, 0]] = lyrics.l.lit(app.player.position()) as [number, number][];
      setLight((last) => (last[0] === line && last[1] === sung ? last : [line, sung]));
    };
    frame = requestAnimationFrame(follow);
    return () => cancelAnimationFrame(frame);
  }, [lyrics]);
  const [i, sung] = light;
  const chars = [...(lyrics.lines[i]?.[0] ?? "")];
  const next = lyrics.lines[i + 1]?.[0];
  return (
    <div className="sing-lines" aria-live="off">
      <p className="sing-now">
        {lyrics.lines.length === 0 ? "♪" : <><span className="sung">{chars.slice(0, sung).join("")}</span>{chars.slice(sung).join("")}</>}
      </p>
      <p className="sing-next">{next ?? " "}</p>
    </div>
  );
}

/** The guide's notes as bars and your voice over them, sliding past "now" (with reduced motion: in pages). */
function Lane() {
  const app = useApp();
  const sing = useSing();
  const canvas = useRef<HTMLCanvasElement>(null);
  const still = useMedia("(prefers-reduced-motion: reduce)");
  useEffect(() => {
    let frame = 0;
    const draw = () => {
      frame = requestAnimationFrame(draw);
      const c = canvas.current!;
      const [width, height] = [c.clientWidth, c.clientHeight];
      const scale = devicePixelRatio || 1;
      if (c.width !== Math.round(width * scale) || c.height !== Math.round(height * scale)) Object.assign(c, { width: Math.round(width * scale), height: Math.round(height * scale) });
      const g = c.getContext("2d")!;
      g.setTransform(scale, 0, 0, scale, 0, 0);
      g.clearRect(0, 0, width, height);
      const sung = sing.sung;
      if (!sung) return;
      const at = sing.at();
      const [before, after] = [2, 4];
      const span = before + after;
      const from = still ? Math.floor(at / span) * span : at - before;
      const lane = JSON.parse(sung.lane(from, from + span)) as { notes: [number, number, number][]; line: [number, number | null][]; low: number; high: number };
      const x = (t: number) => ((t - from) / span) * width;
      const y = (midi: number) => height - ((midi - lane.low) / Math.max(1, lane.high - lane.low)) * height;
      const fg = getComputedStyle(c).color;
      g.fillStyle = fg;
      g.globalAlpha = 0.22;
      for (const [start, end, midi] of lane.notes) {
        g.beginPath();
        g.roundRect(x(start), y(midi) - 6, Math.max(2, x(end) - x(start)), 12, 6);
        g.fill();
      }
      g.globalAlpha = 1;
      g.strokeStyle = "rgb(246 196 83)";
      g.lineWidth = 4;
      g.lineCap = g.lineJoin = "round";
      g.beginPath();
      let down = false;
      for (const [t, midi] of lane.line) {
        if (midi === null) down = false;
        else if (down) g.lineTo(x(t), y(midi));
        else {
          g.moveTo(x(t), y(midi));
          g.lineTo(x(t), y(midi)); // a lone point still shows
          down = true;
        }
      }
      g.stroke();
      g.globalAlpha = 0.35;
      g.strokeStyle = fg;
      g.lineWidth = 2;
      g.beginPath();
      g.moveTo(x(at), 0);
      g.lineTo(x(at), height);
      g.stroke();
      g.globalAlpha = 1;
    };
    frame = requestAnimationFrame(draw);
    return () => cancelAnimationFrame(frame);
  }, [still, app]);
  return <canvas ref={canvas} className="sing-lane" role="img" aria-label={w.lane} />;
}

function Level() {
  const sing = useSing();
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let value = 0;
    const timer = setInterval(() => {
      value = value * 0.7 + (sing.micOn ? wasm.meterValue(sing.level * sing.level) : 0) * 0.3;
      const el = bar.current;
      if (!el) return;
      (el.firstElementChild as HTMLElement).style.transform = `scaleX(${value})`;
      el.setAttribute("aria-valuenow", String(Math.round(value * 100)));
    }, 50);
    return () => clearInterval(timer);
  }, [sing]);
  return (
    <div className="sing-level">
      <Mic aria-hidden="true" />
      <div className="meter" ref={bar} role="meter" aria-label={w.level} aria-valuemin={0} aria-valuemax={100} aria-valuenow={0}>
        <span />
      </div>
    </div>
  );
}

function Pop({ label, icon, children }: { label: string; icon: ReactNode; children: ReactNode }) {
  return (
    <Popover>
      <PopoverTrigger className="btn small">
        {icon}
        {label}
      </PopoverTrigger>
      <PopoverContent className="sing-pop" sideOffset={8} aria-label={label}>
        {children}
      </PopoverContent>
    </Popover>
  );
}

function Slide({ label, value, min = 0, max, step, show, onChange }: { label: string; value: number; min?: number; max: number; step: number; show: (v: number) => string; onChange: (v: number) => void }) {
  return (
    <div className="sing-slide">
      <span className="caption">{label}</span>
      <Range label={label} value={value} min={min} max={max} step={step} format={show} onChange={onChange} />
      <span className="caption num dim">{show(value)}</span>
    </div>
  );
}

function Bar() {
  const app = useApp();
  const sing = useSing();
  const m = sing.mic;
  const sung = sing.sung;
  const names = useMemo(() => wasm.noteNames(), []);
  const [root, minor] = sung?.key() ?? [];
  const percent = (v: number) => `${v} %`;
  return (
    <div className="sing-bar" role="toolbar" aria-label={w.sing}>
      <Pop label={sung?.keyText() || w.key} icon={<KeyRound aria-hidden="true" />}>
        <p className="caption dim">{w.keyTip}</p>
        <div className="sing-keys">
          {[false, true].map((isMinor) =>
            names.map((name, n) => (
              <button type="button" key={`${n}${isMinor}`} className={`btn small ${root === n && !!minor === isMinor ? "primary" : ""}`} aria-pressed={root === n && !!minor === isMinor} onClick={() => sing.pickKey(n, isMinor)}>
                {root === n && !!minor === isMinor ? <Check aria-hidden="true" /> : <KeyRound aria-hidden="true" />}
                {name} {isMinor ? w.minor : w.major}
              </button>
            )),
          )}
        </div>
        <button type="button" className="btn small" aria-pressed={root === undefined} onClick={() => sing.pickKey(-1, false)}>
          <AudioLines aria-hidden="true" />
          {w.allNotes}
        </button>
      </Pop>
      <div className="sing-transpose">
        <IconButton label={w.down} onClick={() => sing.transposeBy(-1)}><Minus aria-hidden="true" /></IconButton>
        <span className="num">{w.transpose(sing.semis)}</span>
        <IconButton label={w.up} onClick={() => sing.transposeBy(1)}><Plus aria-hidden="true" /></IconButton>
      </div>
      <Pop label={w.autoTune} icon={<AudioLines aria-hidden="true" />}>
        <label className="sing-switch">
          <span>{w.autoTune}</span>
          <Switch className="switch" checked={m.tuneOn} onCheckedChange={(tuneOn) => sing.set({ tuneOn })}>
            <SwitchThumb className="switch-thumb" />
          </Switch>
        </label>
        <Slide label={w.strength} value={Math.round(m.strength * 100)} max={100} step={5} show={percent} onChange={(v) => sing.set({ strength: v / 100 })} />
        <Slide label={w.humanize} value={Math.round(m.humanize * 100)} max={100} step={5} show={percent} onChange={(v) => sing.set({ humanize: v / 100 })} />
      </Pop>
      <Pop label={w.reverb} icon={<Waves aria-hidden="true" />}>
        <Slide label={w.reverbOn} value={Math.round(m.reverb * 100)} max={100} step={5} show={percent} onChange={(v) => sing.set({ reverb: v / 100 })} />
      </Pop>
      <Pop label={w.guideVoice} icon={<UserRound aria-hidden="true" />}>
        <Slide label={w.guideHint} value={Math.round((app.player.guide ?? 0) * 100)} max={100} step={5} show={percent} onChange={(v) => app.player.setGuide(v / 100)} />
      </Pop>
      <Pop label={w.micLevel} icon={<Volume2 aria-hidden="true" />}>
        <Slide label={w.micLevelHint} value={m.gainDb} min={-12} max={12} step={1} show={(v) => `${v > 0 ? "+" : ""}${v} dB`} onChange={(gainDb) => sing.set({ gainDb })} />
      </Pop>
      <button type="button" className={`btn small ${m.hearMyself ? "primary" : ""}`} aria-pressed={m.hearMyself} title={w.hearTip} onClick={() => sing.set({ hearMyself: !m.hearMyself })}>
        <Headphones aria-hidden="true" />
        {w.hear}
      </button>
      <button type="button" className={`btn small record ${sing.recording ? "on" : ""}`} aria-pressed={sing.recording} title={w.recordTip} disabled={!sing.micOn} onClick={() => void sing.record(!sing.recording)}>
        {sing.recording ? <Square aria-hidden="true" /> : <Disc aria-hidden="true" />}
        {sing.recording ? w.recording : w.record}
      </button>
    </div>
  );
}

function Banner() {
  const sing = useSing();
  const say = sing.micError || sing.say;
  return (
    <>
      {say && (
        <div className="sing-banner" role="alert">
          <span>{say}</span>
          {sing.micError ? (
            <button type="button" className="btn small" onClick={() => void sing.startMic()}><RotateCw aria-hidden="true" />{w.tryAgain}</button>
          ) : (
            sing.late && <button type="button" className="btn small" onClick={() => sing.useMonitor()}>{sing.interfaceMic ? <Headphones aria-hidden="true" /> : <HeadphoneOff aria-hidden="true" />}{sing.interfaceMic ? w.useMonitor : w.hearOff}</button>
          )}
        </div>
      )}
      {sing.unsaved && (
        <div className="sing-banner" role="alert">
          <span>{w.full}</span>
          <button type="button" className="btn small" onClick={() => sing.saveUnsaved(save)}><Save aria-hidden="true" />{w.saveFile}</button>
        </div>
      )}
    </>
  );
}

function Score() {
  const sing = useSing();
  const card = sing.card;
  useEffect(() => {
    if (!card) return;
    const timer = setTimeout(() => sing.cardSeen(), 10_000);
    return () => clearTimeout(timer);
  }, [card]);
  if (!card) return null;
  return (
    <div className="sing-score" role="status">
      <p>{w.youSang(card.title)}</p>
      <p className="sing-big num">{card.score}</p>
      <p className="caption">{card.newBest ? w.newBest : w.best(card.best)}</p>
      <button type="button" className="btn primary" onClick={() => sing.cardSeen()}><Check aria-hidden="true" />{t.ok}</button>
    </div>
  );
}

export default function SingPage() {
  const app = useApp();
  const sing = useSing();
  // another page opened: Sing closes, the mic is let go
  useEffect(() => () => void setTimeout(() => location.hash.startsWith("#/sing") || sing.close()), [sing]);
  const id = sing.song ?? app.player.current;
  const s = id ? app.library.get(id) : undefined;
  const heading = s ? `${s.title} · ${s.credit || t.unknownArtist}` : w.sing;
  const done = () => {
    sing.close();
    app.go("playing");
  };
  return (
    <div className="sing">
      <div className="sing-top">
        <button type="button" className="btn small" title={w.doneTip} onClick={done}><ChevronLeft aria-hidden="true" />{w.done}</button>
        <h1 className="sing-title" title={heading}>{heading}</h1>
        <button type="button" className="btn small" title={w.micTip} onClick={() => app.set({ dialog: { kind: "mic" } })}><Settings2 aria-hidden="true" />{w.microphone}</button>
      </div>
      <Banner />
      <Score />
      {sing.stage === "closed" && (
        <Empty icon={<Mic />} title={s ? w.sing : w.playFirst}>
          {s && (
            <>
              <p className="caption">{w.startHint}</p>
              <button type="button" className="btn primary" onClick={() => void sing.open()}><Mic aria-hidden="true" />{w.start}</button>
            </>
          )}
          <p><PageLink page="guides/sing-and-record" keep className="btn small"><BookOpen aria-hidden="true" />{t.singGuide}</PageLink></p>
        </Empty>
      )}
      {sing.stage === "asking" && (
        <Empty icon={<Headphones />} title={w.askTitle}>
          <p className="caption">{w.askBody}</p>
          <div className="dialog-actions">
            <button type="button" className="btn" onClick={() => void sing.listenOn(false)}><Speaker aria-hidden="true" />{w.speakers}</button>
            <button type="button" className="btn primary" onClick={() => void sing.listenOn(true)}><Headphones aria-hidden="true" />{w.headphones}</button>
          </div>
          <p><PageLink page="guides/sing-and-record" keep className="btn small"><BookOpen aria-hidden="true" />{t.singGuide}</PageLink></p>
        </Empty>
      )}
      {sing.stage === "unsplit" && (
        <Empty icon={<Scissors />} title={w.splitFirst}>
          <p className="caption">{sing.note || w.splitFirstBody}</p>
          <button type="button" className="btn primary" onClick={() => void sing.split()}><Scissors aria-hidden="true" />{w.splitAndSing}</button>
        </Empty>
      )}
      {sing.stage === "splitting" && (
        <Empty icon={<Scissors />} title={w.splitFirst}>
          <p className="caption" role="status">{w.splitting}</p>
          <SplitProgress />
        </Empty>
      )}
      {sing.stage === "singing" && (
        <>
          {id && <Lines id={id} />}
          <Lane />
          <Level />
          <Bar />
        </>
      )}
    </div>
  );
}
