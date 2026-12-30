// The site's text pages (card #1816, stage 5): src/<lang>/*.html written into the built app (site/dist),
// each with its twin in the other language. Static HTML and one stylesheet: no script, nothing from
// another server. After `vite build`:  bun pages/build.mjs  (or: node pages/build.mjs [outdir])
//
// A source is a body fragment after one <!--{"title","description"}--> comment. In it:
//   href="@/guides/"   a page in the same language      href="@app"   the app
//   src="name.webp"    a picture from img/              data-icon="x" a Lucide icon before a link's words
//   <!--if:ads-->…<!--/if-->, <!--if:!ads-->…<!--/if--> and <!--ads--> (where <page>.ads.html goes)
// SPDX-License-Identifier: GPL-3.0-or-later
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const site = path.join(here, "..");

export const LANGS = [
  // hreflang and og:locale take ISO 639-1 codes only (FILIPINO_BLUEPRINT.md §3)
  { key: "en", dir: "", html: "en", hreflang: "en", og: "en_US", name: "English" },
  { key: "fil", dir: "fil/", html: "fil-PH", hreflang: "tl-PH", og: "tl_PH", name: "Filipino" },
];

export const PAGES = [
  "about", "guides", "guides/remove-vocals", "guides/sing-and-record", "guides/microphone-setup",
  "guides/how-splitting-works", "guides/lyrics", "guides/files-and-folders", "guides/your-data-and-storage",
  "faq", "contact", "terms", "licences", "privacy",
];

const WORDS = {
  en: { skip: "Skip to the text", guides: "Guides", faq: "FAQ", about: "About", contact: "Contact", privacy: "Privacy", terms: "Terms", licences: "Licences", open: "Open the app", menu: "Pages", more: "More", language: "Language", all: "All guides", try: "Open Radiance Music", by: "Radiance Music, by Radiance Innovation Centers in the Philippines." },
  fil: { skip: "Lumaktaw sa teksto", guides: "Mga gabay", faq: "Mga tanong", about: "Tungkol", contact: "Makipag-ugnayan", privacy: "Privacy", terms: "Mga tuntunin", licences: "Mga lisensya", open: "Buksan ang app", menu: "Mga page", more: "Iba pa", language: "Wika", all: "Lahat ng gabay", try: "Buksan ang Radiance Music", by: "Radiance Music, gawa ng Radiance Innovation Centers in the Philippines." },
};

const ICONS = {
  "arrow-left": "arrow-left", book: "book-open", help: "circle-question-mark", info: "info", mail: "mail", play: "play",
  scissors: "scissors", mic: "mic", headphones: "headphones", layers: "layers", text: "text-align-start", folder: "folder",
  drive: "hard-drive", shield: "shield", file: "file-text", scale: "scale", languages: "languages",
};

async function icons(modules) {
  const out = {};
  for (const [name, file] of Object.entries(ICONS)) {
    const { __iconData } = await import(pathToFileURL(path.join(modules, "lucide-react/dist/esm/icons", `${file}.mjs`)));
    const nodes = __iconData.node.map(([tag, attrs]) => `<${tag} ${Object.entries(attrs).filter(([k]) => k !== "key").map(([k, v]) => `${k}="${v}"`).join(" ")}/>`).join("");
    out[name] = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">${nodes}</svg>`;
  }
  return out;
}

export const escape = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** A WebP's width and height, from its header. */
export function webpSize(b) {
  const kind = b.toString("ascii", 12, 16);
  if (kind === "VP8 ") return [b.readUInt16LE(26) & 0x3fff, b.readUInt16LE(28) & 0x3fff];
  if (kind === "VP8L") {
    const v = b.readUInt32LE(21);
    return [(v & 0x3fff) + 1, ((v >> 14) & 0x3fff) + 1];
  }
  if (kind === "VP8X") return [b.readUIntLE(24, 3) + 1, b.readUIntLE(27, 3) + 1];
  throw new Error("not a WebP");
}

function source(lang, page, ads) {
  const file = (name) => path.join(here, "src", lang, name);
  const at = fs.existsSync(file(`${page}.html`)) ? `${page}.html` : `${page}/index.html`;
  const text = fs.readFileSync(file(at), "utf8");
  const head = /^<!--(\{.*?\})-->\n/.exec(text);
  if (!head) throw new Error(`${lang}/${at}: no title and description`);
  const extra = file(`${page}.ads.html`);
  const body = text
    .slice(head[0].length)
    .replace("<!--ads-->\n", () => (ads && fs.existsSync(extra) ? fs.readFileSync(extra, "utf8") : ""))
    .replace(/<!--if:(!?)ads-->([\s\S]*?)<!--\/if-->/g, (_, not, inside) => (ads !== !!not ? inside : ""))
    .replace(/<!--[\s\S]*?-->/g, "");
  return { ...JSON.parse(head[1]), body };
}

/**
 * Writes the pages into `out`. `url`: the site's address ("" while it isn't decided: every page says
 * noindex, and there is no canonical, hreflang or sitemap, which all need an address). `ads`: the Ads
 * part of Privacy, only once ads are really on.
 */
export async function build({ out = path.join(site, "dist"), url, ads, modules = path.join(site, "node_modules") } = {}) {
  const settings = JSON.parse(fs.readFileSync(path.join(here, "site.json"), "utf8"));
  url ??= settings.url;
  ads ??= settings.ads;
  if (url && !/^https:\/\/[^?#]+$/.test(url)) throw new Error(`site.json: "url" must be an https address, not ${url}`);
  if (url && !url.endsWith("/")) url += "/";
  const icon = await icons(modules);
  const assets = path.join(out, "pages-assets");
  fs.rmSync(assets, { recursive: true, force: true });
  fs.mkdirSync(assets, { recursive: true });

  // names carry their content's hash: the app's service worker keeps what it has seen
  const kept = new Map();
  const asset = (from, data = fs.readFileSync(from)) => {
    if (kept.has(from)) return kept.get(from);
    const ext = path.extname(from);
    const name = `${path.basename(from, ext)}.${createHash("sha256").update(data).digest("hex").slice(0, 8)}${ext}`;
    fs.writeFileSync(path.join(assets, name), data);
    kept.set(from, name);
    return name;
  };
  const css = fs
    .readFileSync(path.join(here, "style.css"), "utf8")
    .replace(/url\("([^"]+\.woff2)"\)/g, (_, f) => `url("${asset(path.join(modules, "@fontsource/poppins/files", f))}")`);
  const style = asset(path.join(here, "style.css"), Buffer.from(css));
  const logo = asset(path.join(site, "app/public/icon.svg"));

  const sitemap = [];
  for (const lang of LANGS) {
    const w = WORDS[lang.key];
    for (const page of PAGES) {
      const { title, description, body } = source(lang.key, page, ads);
      const where = `${lang.dir}${page}/`;
      const root = "../".repeat(where.split("/").length - 1);
      const here_ = (p, l = lang) => `${root}${l.dir}${p}/`;
      const full = `${title} | Radiance Music`;

      const content = body
        .replace(/href="@\/([^"#]*?)\/?"/g, (_, p) => `href="${here_(p)}"`)
        .replace(/href="@app"/g, `href="${root}"`)
        .replace(/<a ([^>]*?)data-icon="([a-z-]+)"([^>]*)>/g, (_, a, name, b) => {
          if (!icon[name]) throw new Error(`${where}: no icon ${name}`);
          return `<a ${a}${b.trimStart()}>${icon[name]}`;
        })
        .replace(/<img src="([^"]+)"/g, (_, file) => {
          const from = path.join(here, "img", file);
          const [width, height] = webpSize(fs.readFileSync(from));
          return `<img src="${root}pages-assets/${asset(from)}" width="${width}" height="${height}" loading="lazy" decoding="async"`;
        });

      const link = (p, name, words, cls = "") =>
        `<a href="${here_(p)}"${cls ? ` class="${cls}"` : ""}${page === p ? ' aria-current="page"' : ""}>${icon[name]}<span>${words}</span></a>`;
      const languages = LANGS.map((l) => `<a href="${here_(page, l)}" hreflang="${l.hreflang}" lang="${l.html}"${l === lang ? ' aria-current="true"' : ""}>${l === lang ? icon.languages : ""}<span>${l.name}</span></a>`).join("");
      const guide = page.startsWith("guides/");

      const meta = [];
      if (!url) meta.push('<meta name="robots" content="noindex">');
      else {
        meta.push(`<link rel="canonical" href="${url}${where}">`);
        for (const l of LANGS) meta.push(`<link rel="alternate" hreflang="${l.hreflang}" href="${url}${l.dir}${page}/">`);
        meta.push(`<link rel="alternate" hreflang="x-default" href="${url}${page}/">`);
        meta.push(`<meta property="og:url" content="${url}${where}">`, `<meta property="og:image" content="${url}icon-512.png">`);
        sitemap.push({ where, page });
      }

      const html = `<!DOCTYPE html>
<html lang="${lang.html}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer">
<meta name="color-scheme" content="dark">
<meta name="theme-color" content="#000000">
<title>${escape(full)}</title>
<meta name="description" content="${escape(description)}">
<meta property="og:type" content="${guide ? "article" : "website"}">
<meta property="og:site_name" content="Radiance Music">
<meta property="og:title" content="${escape(full)}">
<meta property="og:description" content="${escape(description)}">
<meta property="og:locale" content="${lang.og}">
<meta property="og:locale:alternate" content="${LANGS.find((l) => l !== lang).og}">
${meta.join("\n")}
<link rel="icon" href="${root}pages-assets/${logo}" type="image/svg+xml">
<link rel="stylesheet" href="${root}pages-assets/${style}">
</head>
<body>
<a class="skip" href="#text">${w.skip}</a>
<header>
<a class="brand" href="${root}"><img src="${root}pages-assets/${logo}" alt="" width="28" height="28"><span>Radiance Music</span></a>
<nav class="languages" aria-label="${w.language}">${languages}</nav>
<nav class="pages" aria-label="${w.menu}">${link("guides", "book", w.guides)}${link("faq", "help", w.faq)}${link("about", "info", w.about)}<a class="btn primary" href="${root}">${icon.play}<span>${w.open}</span></a></nav>
</header>
<main id="text">
${guide ? `<p class="back"><a href="${here_("guides")}">${icon["arrow-left"]}<span>${w.all}</span></a></p>\n` : ""}${content.trim()}
${guide ? `<p><a class="btn primary" href="${root}">${icon.play}<span>${w.try}</span></a></p>\n` : ""}</main>
<footer>
<nav aria-label="${w.more}">${link("about", "info", w.about)}${link("guides", "book", w.guides)}${link("faq", "help", w.faq)}${link("contact", "mail", w.contact)}${link("privacy", "shield", w.privacy)}${link("terms", "file", w.terms)}${link("licences", "scale", w.licences)}</nav>
<p>${w.by}</p>
</footer>
</body>
</html>
`;
      fs.mkdirSync(path.join(out, where), { recursive: true });
      fs.writeFileSync(path.join(out, where, "index.html"), html);
    }
  }

  // a language's own folder has no page of its own: it leads to its guides (no server rule, no script)
  for (const lang of LANGS.filter((l) => l.dir)) {
    fs.writeFileSync(path.join(out, lang.dir, "index.html"), `<!DOCTYPE html>
<html lang="${lang.html}">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; base-uri 'none'; form-action 'none'">
<meta http-equiv="refresh" content="0; url=guides/">
<meta name="robots" content="noindex">
<meta name="color-scheme" content="dark">
<title>${WORDS[lang.key].guides} | Radiance Music</title>
</head>
<body>
<p><a href="guides/">${WORDS[lang.key].guides}</a></p>
</body>
</html>
`);
  }

  // (nothing is disallowed: a crawler has to read a page to see its noindex)
  fs.writeFileSync(path.join(out, "robots.txt"), `User-agent: *\nAllow: /\n${url ? `Sitemap: ${url}sitemap.xml\n` : ""}`);
  const map = path.join(out, "sitemap.xml");
  fs.rmSync(map, { force: true });
  if (url) {
    const entry = ({ where, page }) =>
      `<url><loc>${url}${where}</loc>${LANGS.map((l) => `<xhtml:link rel="alternate" hreflang="${l.hreflang}" href="${url}${l.dir}${page}/"/>`).join("")}</url>`;
    fs.writeFileSync(map, `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n<url><loc>${url}</loc></url>\n${sitemap.map(entry).join("\n")}\n</urlset>\n`);
  }
  return { pages: LANGS.length * PAGES.length, url, ads };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const r = await build(process.argv[2] ? { out: path.resolve(process.argv[2]) } : {});
  console.log(`${r.pages} pages${r.url ? ` for ${r.url}` : " (no address yet: noindex, no sitemap)"}${r.ads ? ", with the Ads part" : ""}`);
}
