import { lazy, Suspense, useEffect, useState, type ComponentProps, type ReactNode } from "react";
import { Music2 } from "lucide-react";
import { useApp } from "../app";

const loadRich = () => import("./rich");
const TipButton = lazy(() => loadRich().then((m) => ({ default: m.TipButton })));
const SdkRange = lazy(() => loadRich().then((m) => ({ default: m.SdkRange })));

/** Something to control: a song in the library, or one playing. */
function useHasSongs() {
  const app = useApp();
  return app.library.count() > 0 || !!app.player.current;
}

/** An icon-only control: named for screen readers, with its name as a tooltip. */
export function IconButton({ label, children, className = "", ...rest }: ComponentProps<"button"> & { label: string; children: ReactNode }) {
  const props = { ...rest, className: `icon-btn ${className}` };
  const plain = (
    <button type="button" aria-label={label} title={label} {...props}>
      {children}
    </button>
  );
  // (an empty library's first visit fetches nothing it doesn't need)
  if (!useHasSongs()) return plain;
  return (
    <Suspense fallback={plain}>
      <TipButton label={label} {...props}>
        {children}
      </TipButton>
    </Suspense>
  );
}

export interface RangeProps {
  label: string;
  value: number;
  max: number;
  min?: number;
  step: number;
  onChange: (v: number) => void;
  onCommit?: (v: number) => void;
  format?: (v: number) => string;
  className?: string;
  disabled?: boolean;
}

export function Range(props: RangeProps) {
  const min = props.min ?? 0;
  const at = `${(100 * (props.value - min)) / (props.max - min)}%`;
  const plain = (
    <div className={`range ${props.className ?? ""}`} aria-disabled="true">
      <div className="range-control">
        <div className="range-track">
          <div className="range-fill" style={{ width: at }} />
        </div>
      </div>
    </div>
  );
  if (!useHasSongs()) return plain;
  return (
    <Suspense fallback={plain}>
      <SdkRange {...props} />
    </Suspense>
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
