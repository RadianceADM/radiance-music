// The side panel: Queue (with what played before above it), Lyrics, Splits.
import { useContext, useState } from "react";
import { Drawer, DrawerBackdrop, DrawerContent, DrawerTitle } from "@ui-sdk/react/drawer";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { ListMusic, Scissors, Text, X } from "lucide-react";
import { useApp } from "../app";
import { say, words } from "../core";
import { t } from "../strings";
import { IconButton, useMedia } from "./common";
import { Lyrics } from "./Lyrics";
import { SplitProgress } from "./Mixer";
import { ROW, Scroller, SongRow, Virtual } from "./SongList";

function Queue() {
  const app = useApp();
  const { player, library } = app;
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const ids = player.queue.ids();
  const index = player.queue.index();
  const playing = !!player.current;
  const before = library.recentlyPlayed().filter((id) => id !== player.current).slice(0, words.recentRows).reverse();
  const coming = ids.slice(index);
  const ahead = Math.max(0, ids.length - index - (playing ? 1 : 0));
  return (
    <div className="panel-scroll" ref={setScroller}>
      <Scroller.Provider value={scroller}>
        <div>
          {before.length > 0 && (
            <>
              <h3>{t.played}</h3>
              <p className="caption dim">{words.playedBeforeNote}</p>
              <div role="list" aria-label={t.played} className="before">
                {before.map((id, i) => (
                  <div role="listitem" key={id} style={{ height: ROW }}>
                    <SongRow id={id} index={i} side onPlay={() => void player.playAgain(id)} />
                  </div>
                ))}
              </div>
            </>
          )}
          <h3>{t.upNext}</h3>
          <p className="caption dim">{!ids.length ? t.queueEmpty : ahead === 0 ? t.queueLast : say("queueNote", "", ahead)}</p>
          <Virtual
            label={t.upNext}
            count={coming.length}
            size={ROW}
            render={(n) => {
              const i = index + n;
              const now = i === index && playing;
              return (
                <SongRow id={coming[n]} index={i} place="queue" side now={now} onPlay={() => void player.playAt(i)} onMove={now ? undefined : (from, to) => player.move(from, to)} onRemove={() => player.unqueue(i)} />
              );
            }}
          />
        </div>
      </Scroller.Provider>
    </div>
  );
}

function Splits() {
  const app = useApp();
  const { player, library } = app;
  const now = player.splitQueue.now();
  const waiting = player.splitQueue.waiting();
  const row = (id: string, note: string) => (
    <div className="split-item" key={id}>
      <span className="row-words">
        <span className="row-title">{library.get(id)?.title}</span>
        <span className="row-sub">{note}</span>
      </span>
      <IconButton label={t.cancelSplit(library.get(id)?.title ?? "")} onClick={() => player.cancelSplit(id)}>
        <X aria-hidden="true" />
      </IconButton>
    </div>
  );
  return (
    <div className="panel-scroll">
      {!now && !waiting.length ? (
        <p className="caption dim">{words.nothingToSplit}</p>
      ) : (
        <>
          <h3>{words.splittingNowHeading}</h3>
          {now && row(now, words.splittingNow)}
          {now && <SplitProgress />}
          {waiting.map((id, i) => row(id, say("splitPlace", "", i + 1)))}
        </>
      )}
    </div>
  );
}

function Body() {
  const app = useApp();
  const wide = useMedia("(min-width: 1060px)");
  const lyricsHere = app.ui.route.page === "playing" && wide; // Now Playing shows them already
  const tab = lyricsHere && app.ui.panelTab === "lyrics" ? "queue" : app.ui.panelTab;
  return (
    <Tabs className="panel-tabs" value={tab} onValueChange={(v) => app.set({ panelTab: v as string })}>
      <div className="panel-head">
        <TabsList className="tablist" aria-label={t.sidePanel}>
          <TabsTab value="queue" className="tab"><ListMusic aria-hidden="true" />{t.queue}</TabsTab>
          {!lyricsHere && <TabsTab value="lyrics" className="tab"><Text aria-hidden="true" />{t.lyrics}</TabsTab>}
          <TabsTab value="splits" className="tab"><Scissors aria-hidden="true" />{words.splitsTab}</TabsTab>
        </TabsList>
        <IconButton label={t.close} onClick={() => app.set({ panel: false })}>
          <X aria-hidden="true" />
        </IconButton>
      </div>
      <TabsPanel value="queue" className="tabpanel"><Queue /></TabsPanel>
      <TabsPanel value="lyrics" className="tabpanel">{tab === "lyrics" && <Lyrics id={app.player.current} />}</TabsPanel>
      <TabsPanel value="splits" className="tabpanel"><Splits /></TabsPanel>
    </Tabs>
  );
}

export function SidePanel() {
  const app = useApp();
  const docked = useMedia("(min-width: 1300px)");
  useContext(Scroller);
  if (docked) return app.ui.panel ? <aside className="panel" aria-label={t.sidePanel}><Body /></aside> : null;
  return (
    <Drawer open={app.ui.panel} onOpenChange={(open) => app.set({ panel: open })}>
      <DrawerBackdrop className="backdrop" />
      <DrawerContent className="sheet" initialFocus="content">
        <DrawerTitle className="sr-only">{t.sidePanel}</DrawerTitle>
        {app.ui.panel && <Body />}
      </DrawerContent>
    </Drawer>
  );
}
