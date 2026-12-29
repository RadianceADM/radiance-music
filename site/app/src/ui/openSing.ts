// The Sing button: Sing's code is fetched only when it's first pressed.
import type { App } from "../app";

export const openSing = (app: App) => void import("../sing/controller").then((m) => m.singOf(app).open());
