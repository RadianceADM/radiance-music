// Search over the person's own library. (Online results come with stage 4, below "In your library".)
import { useDeferredValue } from "react";
import { Heart, Music2, Search as SearchIcon, X } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";
import { AddButtons } from "../ui/Add";
import { AdSlot, Empty, IconButton } from "../ui/common";
import { SongList } from "../ui/SongList";

export function Search() {
  const app = useApp();
  const { library } = app;
  const q = useDeferredValue(app.ui.search);
  const found = library.search(library.all(), q);
  const chips = q.trim() ? library.suggest(q) : [];
  return (
    <div className="page">
      <h1 className="sr-only">{t.search}</h1>
      <div className="search-box" role="search">
        <SearchIcon aria-hidden="true" />
        <input
          id="search"
          type="search"
          className="input"
          aria-label={t.searchHint}
          placeholder={t.searchHint}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          enterKeyHint="search"
          value={app.ui.search}
          onChange={(e) => app.set({ search: e.target.value })}
        />
        {app.ui.search && (
          <IconButton label={t.cancel} onClick={() => app.set({ search: "" })}>
            <X aria-hidden="true" />
          </IconButton>
        )}
      </div>
      {chips.length > 0 && (
        <div className="chips">
          {chips.map((c) => (
            <button type="button" key={c} className="btn small" onClick={() => app.set({ search: c })}>
              <Heart aria-hidden="true" />
              {c}
            </button>
          ))}
        </div>
      )}
      <AdSlot name="search" />
      {!library.songs.size ? (
        <Empty icon={<Music2 />} title={t.libraryEmpty}><AddButtons /></Empty>
      ) : (
        <section aria-label={t.results} data-results="library">
          <h2>{q.trim() ? t.results : t.yourSongs}</h2>
          {found.length ? <SongList ids={found} label={q.trim() ? t.results : t.yourSongs} /> : <Empty icon={<SearchIcon />} title={t.noMatch(q.trim())} />}
        </section>
      )}
      {/* stage 4: online results go here */}
    </div>
  );
}
