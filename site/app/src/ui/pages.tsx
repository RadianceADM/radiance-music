// The site's text pages (guides, FAQ, privacy...) as links from the app. They're plain HTML beside
// it, in English and Filipino; a browser set to Filipino gets the Filipino ones.
import type { ComponentProps } from "react";
import { BookOpen, CircleQuestionMark, FileText, Info, Mail, Scale, Shield } from "lucide-react";
import { useApp } from "../app";
import { t } from "../strings";

const filipino = /^(fil|tl)\b/i;
export const pageUrl = (page: string) => new URL(`${filipino.test(navigator.language) ? "fil/" : ""}${page}/`, document.baseURI).href;

export const ABOUT_PAGES = [
  ["guides", t.guides, BookOpen],
  ["faq", t.faq, CircleQuestionMark],
  ["about", t.aboutPage, Info],
  ["contact", t.contact, Mail],
  ["terms", t.terms, FileText],
  ["licences", t.licences, Scale],
  ["privacy", t.privacy, Shield],
] as const;

/** In the same tab; in a new one while something plays (or `keep`), so it isn't cut off. */
export function PageLink({ page, keep, ...rest }: ComponentProps<"a"> & { page: string; keep?: boolean }) {
  const away = useApp().player.playing || keep;
  return <a {...rest} href={pageUrl(page)} target={away ? "_blank" : undefined} rel={away ? "noopener" : undefined} />;
}
