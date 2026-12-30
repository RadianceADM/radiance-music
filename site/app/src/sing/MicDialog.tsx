// Microphone settings, the desktop's dialog: your mic, where you hear it, the delay.
import "./sing.css";
import { useEffect, useState, type ReactNode } from "react";
import { Switch, SwitchThumb } from "@ui-sdk/react/switch";
import { BookOpen, Mic, Play } from "lucide-react";
import { useApp } from "../app";
import { Range } from "../ui/common";
import { Frame } from "../ui/Dialogs";
import { PageLink } from "../ui/pages";
import { t } from "../strings";
import { useSing } from "./useSing";
import { isInterface, w } from "./words";

function Field({ id, label, hint, children }: { id: string; label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="mic-row">
      <span className="row-words">
        <label htmlFor={id}>{label}</label>
        {hint && <span className="caption dim">{hint}</span>}
      </span>
      {children}
    </div>
  );
}

export default function MicDialog() {
  const app = useApp();
  const sing = useSing();
  const m = sing.mic;
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  useEffect(() => {
    const media = navigator.mediaDevices;
    if (!media) return;
    const list = () => void media.enumerateDevices().then(setDevices);
    list();
    media.addEventListener("devicechange", list);
    return () => media.removeEventListener("devicechange", list);
  }, [sing.micOn]); // names are told only once the mic is allowed
  const of = (kind: string) => devices.filter((d) => d.kind === kind && d.deviceId && d.deviceId !== "default" && d.label);
  const inputs = of("audioinput");
  const outputs = of("audiooutput");
  const canChoose = "setSinkId" in AudioContext.prototype;
  return (
    <Frame app={app} title={w.microphoneTitle}>
      <p><PageLink page="guides/microphone-setup" keep className="btn small"><BookOpen aria-hidden="true" />{t.micGuide}</PageLink></p>
      <h3>{w.yourMic}</h3>
      <p className="caption dim">{w.yourMicHint}</p>
      <Field id="mic-input" label={w.input} hint={inputs.length ? w.inputHint : w.namesLater}>
        <select id="mic-input" className="input" value={m.input ?? ""} onChange={(e) => sing.set({ input: e.target.value || null })}>
          <option value="">{w.automatic}</option>
          {inputs.map((d) => <option key={d.deviceId} value={d.deviceId}>{d.label}</option>)}
        </select>
      </Field>
      <Field id="mic-channel" label={w.channel} hint={w.channelHint}>
        <select id="mic-channel" className="input" value={m.channel} onChange={(e) => sing.set({ channel: Number(e.target.value) })}>
          <option value={0}>1</option>
          <option value={1}>2</option>
        </select>
      </Field>
      <h3>{w.whereHear}</h3>
      <p className="caption dim">{w.whereHearHint}</p>
      {canChoose ? (
        <Field id="mic-output" label={w.output} hint={w.outputHint}>
          <select id="mic-output" className="input" value={m.output ?? ""} onChange={(e) => sing.set({ output: e.target.value || null })}>
            <option value="">{w.automatic}</option>
            {outputs.map((d) => <option key={d.deviceId} value={d.deviceId}>{d.label}</option>)}
          </select>
        </Field>
      ) : (
        <p className="caption">{w.noOutputs}</p>
      )}
      <Field id="mic-hear" label={w.hear} hint={sing.interfaceMic || isInterface(inputs.find((d) => d.deviceId === m.input)?.label ?? "", m.channel) ? w.hearHint : w.hearHintWeb}>
        <Switch id="mic-hear" className="switch" aria-label={w.hear} checked={m.hearMyself} onCheckedChange={(hearMyself) => sing.set({ hearMyself })}>
          <SwitchThumb className="switch-thumb" />
        </Switch>
      </Field>
      <Field id="mic-listening" label={w.listening} hint={w.listeningHint}>
        <select
          id="mic-listening"
          className="input"
          value={m.headphones === null ? "" : m.headphones ? "h" : "s"}
          onChange={(e) => {
            const headphones = e.target.value === "" ? null : e.target.value === "h";
            sing.set({ headphones, ...(headphones === null ? {} : { hearMyself: headphones }) });
          }}
        >
          <option value="">{w.askMe}</option>
          <option value="h">{w.headphones}</option>
          <option value="s">{w.speakers}</option>
        </select>
      </Field>
      <h3>{w.delay}</h3>
      <p>
        {w.measured}: <span className="dim">{sing.measured ? w.ms(sing.measured) : w.notMeasured}</span>
      </p>
      <div className="mic-row">
        <span className="row-words">
          <span>{w.nudge}</span>
          <span className="caption dim">{w.nudgeHint}</span>
        </span>
        <Range label={w.nudge} value={m.nudgeMs} min={-100} max={100} step={5} format={(v) => `${v} ms`} onChange={(nudgeMs) => sing.set({ nudgeMs })} />
        <span className="caption num">{m.nudgeMs} ms</span>
      </div>
      <div className="mic-row">
        <span className="row-words">
          <span>{w.test}</span>
          <span className="caption dim">{sing.stage === "closed" ? w.testHint : w.testBusy}</span>
        </span>
        <button type="button" className="btn small" disabled={sing.stage !== "closed"} onClick={() => void sing.test()}>
          {sing.micOn && sing.stage === "closed" ? <Mic aria-hidden="true" /> : <Play aria-hidden="true" />}
          {w.test}
        </button>
      </div>
      {sing.micError && sing.stage === "closed" && <p className="caption" role="alert">{sing.micError}</p>}
    </Frame>
  );
}
