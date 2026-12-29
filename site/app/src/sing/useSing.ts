import { useSyncExternalStore } from "react";
import { useApp } from "../app";
import { singOf } from "./controller";

export function useSing() {
  const sing = singOf(useApp());
  useSyncExternalStore(sing.subscribe, () => sing.version);
  return sing;
}
