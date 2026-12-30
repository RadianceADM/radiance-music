// The built pages: every page has its twin, links and pictures resolve, nothing comes from another
// server, titles and descriptions are unique, the HTML is valid, the Ads part is absent until it's on.
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { HtmlValidate } from "html-validate";
import { build, LANGS, PAGES } from "../build.mjs";

const URL_ = "https://example.test/music/";
const dirs = [];
async function built(options) {
  const out = fs.mkdtempSync(path.join(os.tmpdir(), "pages-"));
  dirs.push(out);
  fs.writeFileSync(path.join(out, "index.html"), "the app");
  await build({ out, ...options });
  return out;
}
const read = (out, where) => fs.readFileSync(path.join(out, where, "index.html"), "utf8");
const every = LANGS.flatMap((l) => PAGES.map((p) => ({ lang: l, page: p, where: `${l.dir}${p}/` })));
const one = (html, re) => re.exec(html)?.[1];

let plain, addressed, adsOn;
before(async () => {
  plain = await built({ url: "", ads: false });
  addressed = await built({ url: URL_, ads: false });
  adsOn = await built({ url: URL_, ads: true });
});
after(() => dirs.forEach((d) => fs.rmSync(d, { recursive: true, force: true })));

test("every page has its twin, and no source is left out", () => {
  const sources = (lang) => {
    const root = path.join(import.meta.dirname, "../src", lang);
    return fs.readdirSync(root, { recursive: true }).filter((f) => f.endsWith(".html")).map((f) => f.split(path.sep).join("/")).sort();
  };
  assert.deepEqual(sources("en"), sources("fil"));
  assert.equal(sources("en").filter((f) => !f.endsWith(".ads.html")).length, PAGES.length);
  for (const { lang, page, where } of every) {
    const html = read(plain, where);
    assert.match(html, new RegExp(`<html lang="${lang.html}">`), where);
    for (const other of LANGS) assert.match(html, new RegExp(`hreflang="${other.hreflang}" lang="${other.html}"`), `${where} switches to ${other.name}`);
  }
});

test("every internal link, anchor and picture resolves, at any base path", () => {
  for (const { where } of every) {
    const html = read(plain, where);
    for (const [, value] of html.matchAll(/\s(?:href|src)="([^"]*)"/g)) {
      if (/^(https:|mailto:)/.test(value)) continue;
      assert.ok(!value.startsWith("/") && !value.includes("@"), `${where}: ${value} must be relative`);
      if (value.startsWith("#")) {
        assert.ok(html.includes(`id="${value.slice(1)}"`), `${where}: ${value}`);
        continue;
      }
      let target = path.join(plain, where, value);
      assert.ok(target.startsWith(plain), `${where}: ${value} leaves the site`);
      if (value.endsWith("/")) target = path.join(target, "index.html");
      assert.ok(fs.existsSync(target), `${where}: ${value}`);
    }
  }
  const assets = path.join(plain, "pages-assets");
  const css = fs.readFileSync(path.join(assets, fs.readdirSync(assets).find((f) => f.endsWith(".css"))), "utf8");
  for (const [, f] of css.matchAll(/url\("([^"]+)"\)/g)) assert.ok(fs.existsSync(path.join(assets, f)), f);
});

test("a language's folder leads to its guides", () => {
  for (const l of LANGS.filter((l) => l.dir)) {
    const html = read(plain, l.dir);
    assert.match(html, /<meta http-equiv="refresh" content="0; url=guides\/">/, l.name);
    assert.match(html, /<a href="guides\/">/, l.name);
    assert.match(html, /<meta name="robots" content="noindex">/, l.name);
    assert.ok(fs.existsSync(path.join(plain, l.dir, "guides/index.html")), l.name);
  }
});

test("nothing is loaded from elsewhere, and there is no script", () => {
  for (const out of [plain, addressed, adsOn]) {
    for (const { where } of every) {
      const html = read(out, where);
      assert.doesNotMatch(html, /<(script|iframe|object|embed|video|audio|form)\b|\son\w+=/i, where);
      // what a browser fetches by itself: src, and <link> other than the ones that only name an address
      for (const [, v] of html.matchAll(/\ssrc(?:set)?="([^"]*)"/g)) assert.doesNotMatch(v, /^(\w+:|\/\/)/, `${where}: ${v}`);
      for (const [tag] of html.matchAll(/<link [^>]*>/g)) if (!/rel="(canonical|alternate)"/.test(tag)) assert.doesNotMatch(tag, /href="(\w+:|\/\/)/, `${where}: ${tag}`);
      assert.match(html, /default-src 'none'/, where);
    }
  }
  assert.doesNotMatch(fs.readFileSync(path.join(import.meta.dirname, "../style.css"), "utf8"), /@import|url\(\s*["']?(\w+:|\/\/)/);
});

test("titles and descriptions are unique and of a sensible length", () => {
  const seen = new Set();
  for (const { where } of every) {
    const html = read(plain, where);
    const title = one(html, /<title>([^<]*)<\/title>/);
    const description = one(html, /<meta name="description" content="([^"]*)">/);
    for (const v of [title, description]) {
      assert.ok(v && !seen.has(v), `${where}: repeated or missing: ${v}`);
      seen.add(v);
    }
    assert.ok(description.length >= 60 && description.length <= 170, `${where}: description is ${description.length}`);
    assert.equal([...html.matchAll(/<h1[ >]/g)].length, 1, `${where}: one h1`);
  }
});

test("the HTML is valid", async () => {
  const validate = new HtmlValidate({ extends: ["html-validate:recommended", "html-validate:document"], rules: { "require-sri": "off" } });
  for (const out of [plain, adsOn]) {
    for (const { where } of every) {
      const report = await validate.validateString(read(out, where), where);
      assert.deepEqual(report.results.flatMap((r) => r.messages.map((m) => `${where}:${m.line} ${m.ruleId}: ${m.message}`)), []);
    }
  }
});

test("the pages name no YouTube, and the model's licence is said with no question left open", () => {
  for (const out of [plain, adsOn]) for (const { where } of every) {
    assert.doesNotMatch(read(out, where), /youtube|confirming|kinukumpirma/i, where);
    assert.doesNotMatch(read(out, where), /OWNER/, where);
  }
  for (const l of LANGS) {
    const html = read(plain, `${l.dir}licences/`);
    for (const must of ["10.21105/joss.02154", "distributed under a MIT license", "Copyright (c) 2019-present, Deezer SA.", "Permission is hereby granted"]) assert.ok(html.includes(must), `${l.name}: ${must}`);
  }
});

test("while the address is undecided: noindex, no canonical, no sitemap", () => {
  for (const { where } of every) {
    const html = read(plain, where);
    assert.match(html, /<meta name="robots" content="noindex">/, where);
    assert.doesNotMatch(html, /rel="canonical"|og:url|rel="alternate"/, where);
  }
  assert.ok(!fs.existsSync(path.join(plain, "sitemap.xml")));
  assert.equal(fs.readFileSync(path.join(plain, "robots.txt"), "utf8"), "User-agent: *\nAllow: /\n");
});

test("with an address: canonical, hreflang both ways, Open Graph, sitemap, robots", () => {
  for (const { page, where } of every) {
    const html = read(addressed, where);
    assert.doesNotMatch(html, /noindex/, where);
    assert.equal(one(html, /<link rel="canonical" href="([^"]*)">/), URL_ + where);
    assert.match(html, new RegExp(`hreflang="en" href="${URL_}${page}/"`), where);
    assert.match(html, new RegExp(`hreflang="tl-PH" href="${URL_}fil/${page}/"`), where);
    assert.match(html, new RegExp(`hreflang="x-default" href="${URL_}${page}/"`), where);
    assert.match(html, /property="og:image"/, where);
  }
  const map = fs.readFileSync(path.join(addressed, "sitemap.xml"), "utf8");
  assert.deepEqual([...map.matchAll(/<loc>([^<]*)<\/loc>/g)].map((m) => m[1]).sort(), [URL_, ...every.map((e) => URL_ + e.where)].sort());
  assert.match(fs.readFileSync(path.join(addressed, "robots.txt"), "utf8"), new RegExp(`Sitemap: ${URL_}sitemap.xml`));
});

test("the Ads part is absent while the switch is off, and there when it's on", () => {
  assert.equal(JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "../site.json"), "utf8")).ads, false);
  for (const out of [plain, addressed]) for (const { where } of every) assert.doesNotMatch(read(out, where), /AdSense|aboutads|id="ads"|certified consent|OWNER/, where);
  for (const l of LANGS) {
    const html = read(adsOn, `${l.dir}privacy/`);
    for (const must of ["AdSense", "id=\"ads\"", "google.com/settings/ads", "aboutads.info/choices", "local storage", "Switzerland"]) assert.ok(html.includes(must), `${l.name}: ${must}`);
    assert.doesNotMatch(html, /no ads|walang ads/i, `${l.name}: the no-ads line goes when ads come`);
    assert.match(read(plain, `${l.dir}privacy/`), l.key === "en" ? /no ads, no analytics/ : /walang ads, analytics/);
  }
});
