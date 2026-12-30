// Adding songs: files, a whole folder (where the browser can), or dropped anywhere.
import { useEffect } from "react";
import { BookOpen, FolderPlus, Plus, Upload, X } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";
import { PageLink } from "./pages";

export const canPickFolder = "webkitdirectory" in HTMLInputElement.prototype && matchMedia("(pointer: fine)").matches;

const pick = (folder: boolean) => document.getElementById(folder ? "add-folder" : "add-files")?.click();
export const pickFiles = () => pick(false);
export const pickFolder = () => pick(true);

export function AddButtons() {
  return (
    <>
      <button type="button" className="btn primary" onClick={pickFiles}><Plus aria-hidden="true" />{t.addSongs}</button>
      {canPickFolder && <button type="button" className="btn" onClick={pickFolder}><FolderPlus aria-hidden="true" />{t.addFolder}</button>}
      <PageLink page="guides/files-and-folders" className="btn"><BookOpen aria-hidden="true" />{t.addGuide}</PageLink>
    </>
  );
}

/** Every file under a dropped folder. */
async function filesIn(entry: any): Promise<File[]> {
  if (entry.isFile) return new Promise((done) => entry.file((f: File) => done([f]), () => done([])));
  const reader = entry.createReader();
  const all: any[] = [];
  for (;;) {
    const some: any[] = await new Promise((done) => reader.readEntries(done, () => done([])));
    if (!some.length) break;
    all.push(...some);
  }
  return (await Promise.all(all.map(filesIn))).flat();
}

export function AddInputs() {
  const app = useApp();
  useEffect(() => {
    const files = (e: DragEvent) => !!e.dataTransfer?.types.includes("Files");
    let depth = 0;
    const enter = (e: DragEvent) => files(e) && (e.preventDefault(), depth++, app.set({ dropping: true }));
    const over = (e: DragEvent) => files(e) && e.preventDefault();
    const leave = (e: DragEvent) => files(e) && --depth <= 0 && app.set({ dropping: false });
    const drop = (e: DragEvent) => {
      if (!files(e)) return;
      e.preventDefault();
      depth = 0;
      app.set({ dropping: false });
      const entries = [...e.dataTransfer!.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
      const plain = [...e.dataTransfer!.files];
      void (entries.length ? Promise.all(entries.map(filesIn)).then((f) => f.flat()) : Promise.resolve(plain)).then((f) => app.add(f));
    };
    const all = [["dragenter", enter], ["dragover", over], ["dragleave", leave], ["drop", drop]] as const;
    for (const [name, f] of all) addEventListener(name, f as EventListener);
    return () => all.forEach(([name, f]) => removeEventListener(name, f as EventListener));
  }, []);
  const chosen = (e: React.ChangeEvent<HTMLInputElement>) => {
    const files = [...(e.target.files ?? [])];
    e.target.value = "";
    void app.add(files);
  };
  return (
    <>
      <input type="file" id="add-files" hidden multiple accept="audio/*,.mp3,.m4a,.aac,.flac,.wav,.ogg,.oga,.opus,.lrc" onChange={chosen} />
      <input type="file" id="add-folder" hidden onChange={chosen} {...{ webkitdirectory: "" }} />
      {app.ui.dropping && (
        <div className="dropzone" aria-hidden="true">
          <Upload />
          <p>{t.dropHere}</p>
          <p className="caption">{t.stays}</p>
        </div>
      )}
      {app.ui.adding && (
        <div className="adding" role="status">
          <span className="spinner small" aria-hidden="true" />
          <span>{t.adding(app.ui.adding.done + 1, app.ui.adding.of)}</span>
          <button type="button" className="btn small" onClick={() => app.cancelAdding()}><X aria-hidden="true" />{t.cancel}</button>
        </div>
      )}
    </>
  );
}
