// Every free song's credit on one page, as CC BY asks: title, artist, licence, where it's from, and
// what was changed.
import { Gift } from "lucide-react";
import { href } from "../app";
import { t } from "../strings";
import { Licence } from "../ui/Licence";
import { FREE } from "./songs";

export function Credits() {
  return (
    <div className="page free">
      <h1>{t.credits}</h1>
      <p className="dim">{t.creditsHint}</p>
      <div className="buttons">
        <a className="btn" href={href("free")}>
          <Gift aria-hidden="true" />
          {t.free}
        </a>
      </div>
      <ul className="credit-list">
        {FREE.map((f) => (
          <li key={f.sha256}>
            <p className="row-title">“{f.title}” {t.by(f.artist)}</p>
            <p className="caption dim">
              {t.album}: {f.album}. {f.changes} {t.checked(f.checked)}
            </p>
            <p className="caption free-links">
              <Licence id={f.sha256} source />
            </p>
          </li>
        ))}
      </ul>
    </div>
  );
}
