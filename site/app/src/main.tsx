import "@fontsource/poppins/latin-400.css";
import "@fontsource/poppins/latin-500.css";
import "@fontsource/poppins/latin-600.css";
import "@fontsource/poppins/latin-700.css";
import "@fontsource/poppins/latin-800.css";
import "@fontsource/poppins/latin-ext-400.css";
import "@fontsource/poppins/latin-ext-700.css";
import "./styles.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App, setApp } from "./app";
import { loadCore } from "./core";
import { RotateCw } from "lucide-react";
import { Shell } from "./ui/Shell";
import { t } from "./strings";

const root = createRoot(document.getElementById("root")!);
const base = new URL("./", document.baseURI);

const Waiting = ({ text }: { text: string }) => (
  <div className="boot" role="status">
    <span className="spinner" aria-hidden="true" />
    <p>{text}</p>
  </div>
);

const slow = setTimeout(() => root.render(<Waiting text={t.slow} />), 4000);
root.render(<Waiting text={t.loading} />);

loadCore(new URL("engine/pkg/radiance_web_bg.wasm", base))
  .then(() => App.create(base))
  .then((app) => {
    clearTimeout(slow);
    setApp(app);
    root.render(
      <StrictMode>
        <Shell />
      </StrictMode>,
    );
    document.body.dataset.ready = "1";
  })
  .catch((e) => {
    console.error(e);
    clearTimeout(slow);
    root.render(
      <div className="boot" role="alert">
        <p>{t.cantOpen}</p>
        <button type="button" className="btn primary" onClick={() => location.reload()}>
          <RotateCw aria-hidden="true" />
          {t.reload}
        </button>
      </div>,
    );
  });

if ("serviceWorker" in navigator && import.meta.env.PROD) void navigator.serviceWorker.register(new URL("sw.js", base)).catch(() => {});
