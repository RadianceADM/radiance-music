// The UI SDK's tooltips, sliders and song menu. A visitor with songs gets plain controls at first
// and these with their first touch, move or key, so Home loads within the JavaScript budget.
import { useEffect, useSyncExternalStore } from "react";

type Extras = { rich: typeof import("./rich"); menu: typeof import("./menu") };

let extras: Extras | null = null;
let touched = false;
let wanted = false;
let loading = false;
const listeners = new Set<() => void>();
const FIRST = ["pointermove", "pointerdown", "keydown", "focusin", "touchstart"];

function load() {
  if (!touched || !wanted || loading) return;
  loading = true;
  Promise.all([import("./rich"), import("./menu")]).then(
    ([rich, menu]) => {
      // a plain control is drawn again as the SDK's: the focus goes with it
      const held = document.activeElement;
      const name = (el: Element) => el.getAttribute("aria-label") || el.textContent;
      const was = held && held !== document.body ? name(held) : null;
      extras = { rich, menu };
      for (const f of listeners) f();
      if (was) requestAnimationFrame(() => held!.isConnected || [...document.querySelectorAll<HTMLElement>(held!.tagName)].find((el) => name(el) === was)?.focus());
    },
    () => (loading = false),
  );
}

const first = () => {
  touched = true;
  for (const e of FIRST) removeEventListener(e, first, true);
  load();
};
for (const e of FIRST) addEventListener(e, first, { capture: true, passive: true });

const subscribe = (f: () => void) => {
  listeners.add(f);
  return () => void listeners.delete(f);
};

/** The extras once they're here; null while not `want`ed or not yet fetched. */
export function useExtras(want: boolean) {
  const got = useSyncExternalStore(subscribe, () => extras);
  useEffect(() => {
    if (!want) return;
    wanted = true;
    load();
  }, [want]);
  return want ? got : null;
}
