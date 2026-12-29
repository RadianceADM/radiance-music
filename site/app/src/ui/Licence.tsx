// A free song's credit, wherever the song is: who made it, and its licence (CC BY asks for both).
import { freeSong } from "../free/songs";
import { t } from "../strings";

export function Licence({ id, source = false }: { id: string | null | undefined; source?: boolean }) {
  const f = freeSong(id);
  if (!f) return null;
  return (
    <>
      <a className="licence" href={f.licenceUrl} target="_blank" rel="noopener license" aria-label={t.licenceOf(f.title, f.licence)}>
        {f.licence}
      </a>
      {source && (
        <a className="licence" href={f.source} target="_blank" rel="noopener" aria-label={t.sourceOf(f.title)}>
          {t.source}
        </a>
      )}
    </>
  );
}
