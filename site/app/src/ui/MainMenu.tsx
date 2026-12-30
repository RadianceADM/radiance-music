// The main menu (top right).
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/react/menu";
import { BookOpen, Check, Circle, CircleQuestionMark, FolderPlus, Gift, HardDrive, Info, Keyboard, Menu as MenuIcon, Mic, MicVocal, Plus, ScrollText } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";
import { canPickFolder, pickFiles, pickFolder } from "./Add";
import { pageUrl } from "./pages";

export default function MainMenu({ open }: { open: boolean }) {
  const app = useApp();
  const act = (value: string) => {
    if (value === "add") pickFiles();
    else if (value === "folder") pickFolder();
    else if (value === "free" || value === "credits") app.go(value);
    else if (value === "stone" || value === "black") app.setLook(value);
    else if (value !== "guides" && value !== "faq") app.set({ dialog: { kind: value as "mic" | "recordings" | "storage" | "about" | "shortcuts" } });
  };
  const item = (value: string, label: string, Icon: typeof Plus) => (
    <MenuItem className="menu-item" value={value}>
      <Icon aria-hidden="true" />
      <span>{label}</span>
    </MenuItem>
  );
  // (a new tab while something plays, so it isn't cut off)
  const page = (value: string, label: string, Icon: typeof Plus) => (
    <MenuItem className="menu-item" value={value} render={<a href={pageUrl(value)} target={app.player.playing ? "_blank" : undefined} rel="noopener" />}>
      <Icon aria-hidden="true" />
      <span>{label}</span>
    </MenuItem>
  );
  return (
    <Menu defaultOpen={open} onAction={act}>
      <MenuTrigger className="icon-btn" aria-label={t.menu} title={t.menu}>
        <MenuIcon aria-hidden="true" />
      </MenuTrigger>
      <MenuContent className="menu" align="end">
        {item("add", t.addSongs, Plus)}
        {canPickFolder && item("folder", t.addFolder, FolderPlus)}
        <MenuSeparator className="menu-line" />
        {item("black", `${t.look}: ${t.black}`, app.ui.look === "black" ? Check : Circle)}
        {item("stone", `${t.look}: ${t.stone}`, app.ui.look === "stone" ? Check : Circle)}
        <MenuSeparator className="menu-line" />
        {item("mic", t.microphone, Mic)}
        {item("recordings", t.recordings, MicVocal)}
        <MenuSeparator className="menu-line" />
        {item("storage", t.storage, HardDrive)}
        {item("shortcuts", t.shortcuts, Keyboard)}
        {item("free", t.free, Gift)}
        {item("credits", t.credits, ScrollText)}
        <MenuSeparator className="menu-line" />
        {page("guides", t.guides, BookOpen)}
        {page("faq", t.faq, CircleQuestionMark)}
        {item("about", t.about, Info)}
      </MenuContent>
    </Menu>
  );
}
