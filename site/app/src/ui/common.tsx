import { useEffect, useState, type ComponentProps, type ReactNode } from "react";
import { Slider, SliderControl, SliderIndicator, SliderThumb, SliderTrack } from "@ui-sdk/react/slider";
import { Tooltip, TooltipContent, TooltipTrigger } from "@ui-sdk/react/tooltip";
import { Music2 } from "lucide-react";
import { useApp } from "../app";

/** An icon-only control: named for screen readers, with its name as a tooltip. */
export function IconButton({ label, children, className = "", ...rest }: ComponentProps<"button"> & { label: string; children: ReactNode }) {
  return (
    <Tooltip>
      <TooltipTrigger render={<button type="button" aria-label={label} className={`icon-btn ${className}`} {...rest} />}>{children}</TooltipTrigger>
      <TooltipContent className="tip">{label}</TooltipContent>
    </Tooltip>
  );
}

export function Range(props: { label: string; value: number; max: number; min?: number; step: number; onChange: (v: number) => void; onCommit?: (v: number) => void; format?: (v: number) => string; className?: string; disabled?: boolean }) {
  return (
    <Slider
      className={`range ${props.className ?? ""}`}
      value={props.value}
      min={props.min ?? 0}
      max={props.max}
      step={props.step}
      disabled={props.disabled}
      format={props.format}
      onValueChange={(v) => props.onChange(v as number)}
      onValueCommit={(v) => props.onCommit?.(v as number)}
    >
      <SliderControl className="range-control">
        <SliderTrack className="range-track">
          <SliderIndicator className="range-fill" />
          <SliderThumb className="range-thumb" aria-label={props.label} />
        </SliderTrack>
      </SliderControl>
    </Slider>
  );
}

// object URLs of covers, the oldest let go once there are many
const urls = new Map<string, string>();
const KEEP = 600;

export function useCover(id: string | null | undefined, small = true) {
  const app = useApp();
  const has = !!id && !!app.library.get(id)?.cover;
  const key = has ? `${small ? "t" : "c"}:${id}` : "";
  const [, again] = useState(0);
  useEffect(() => {
    if (!key || urls.has(key)) return;
    let live = true;
    void app.library.cover(id!, small).then((blob) => {
      if (!blob) return;
      if (!urls.has(key)) urls.set(key, URL.createObjectURL(blob));
      for (const [old, url] of urls) {
        if (urls.size <= KEEP) break;
        URL.revokeObjectURL(url);
        urls.delete(old);
      }
      if (live) again((n) => n + 1);
    });
    return () => void (live = false);
  }, [key]);
  return key ? urls.get(key) : undefined;
}

export function Art({ id, size, round, className = "" }: { id: string | null | undefined; size?: number; round?: boolean; className?: string }) {
  const url = useCover(id, !size || size <= 220);
  return (
    <span className={`art ${round ? "round" : ""} ${className}`} style={size ? { width: size, height: size } : undefined}>
      {url ? <img src={url} alt="" loading="lazy" decoding="async" /> : <Music2 aria-hidden="true" />}
    </span>
  );
}

/** Where an ad may go one day (never near the player, Now Playing, the queue or a menu). Empty,
 * takes no room and loads nothing now. */
export const AdSlot = ({ name }: { name: string }) => <div data-ad-slot={name} hidden />;

export const Empty = ({ icon, title, children }: { icon: ReactNode; title: string; children?: ReactNode }) => (
  <div className="empty">
    <span className="empty-icon" aria-hidden="true">{icon}</span>
    <p>{title}</p>
    {children}
  </div>
);

export function useMedia(query: string) {
  const [on, set] = useState(() => matchMedia(query).matches);
  useEffect(() => {
    const m = matchMedia(query);
    const heard = () => set(m.matches);
    heard();
    m.addEventListener("change", heard);
    return () => m.removeEventListener("change", heard);
  }, [query]);
  return on;
}

/** The current time of the song, a few times a second while it plays. */
export function useClock(ms = 250) {
  const app = useApp();
  const [at, set] = useState(() => app.player.position());
  useEffect(() => {
    set(app.player.position());
    if (!app.player.playing) return;
    const timer = setInterval(() => set(app.player.position()), ms);
    return () => clearInterval(timer);
  }, [app.player.playing, app.player.current, app.version]);
  return at;
}
