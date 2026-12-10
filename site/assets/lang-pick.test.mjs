// Why this is tested on its own: a wrong pick sends English readers to a Chinese page (or the other way round) on
// their first visit, and a missing memory of a manual choice would bounce people back after they switch language.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

// Evaluate the file as a classic script (what the browser does), so a package.json "type" above it can not change how it loads.
const sandbox = { module: { exports: {} } };
vm.runInNewContext(readFileSync(new URL("./lang-pick.js", import.meta.url), "utf8"), sandbox);
const { detect, pick, redirectFor, SUPPORTED } = sandbox.module.exports;

test("the first browser language the site has a page for decides, like the app", () => {
  assert.equal(detect(["zh-CN", "en-US"]), "zh");
  assert.equal(detect(["en-GB", "zh-CN"]), "en");
  assert.equal(detect(["fr-FR", "zh-TW", "en"]), "fr");
  assert.equal(detect(["ZH-hans"]), "zh");
  assert.equal(detect(["ja-JP", "en"]), "ja");
  assert.equal(detect(["pt-PT"]), "pt");
  assert.equal(detect(["ar-EG"]), "ar");
  assert.equal(detect(["de-AT", "fr"]), "de");
});

test("a language without a page, or nothing at all, gets English", () => {
  assert.equal(detect(["it-IT", "nl"]), "en");
  assert.equal(detect(["est-EE"]), "en", "est (Estonian) is not es (Spanish)");
  assert.equal(detect([]), "en");
  assert.equal(detect(undefined), "en");
});

test("the site lists exactly the nine app languages", () => {
  assert.deepEqual([...SUPPORTED].sort(), ["ar", "de", "en", "es", "fr", "ja", "ko", "pt", "zh"]);
});

test("the Chinese root sends other languages to their folder on the first visit only", () => {
  assert.equal(redirectFor(null, ["en-US"]), "en/");
  assert.equal(redirectFor(null, ["ja-JP"]), "ja/");
  assert.equal(redirectFor(null, ["zh-CN"]), null);
  assert.equal(redirectFor(null, []), "en/");
});

test("a remembered manual choice beats the browser language", () => {
  assert.equal(redirectFor("zh", ["en-US"]), null, "chose Chinese on an English browser");
  assert.equal(redirectFor("en", ["zh-CN"]), "en/", "chose English on a Chinese browser");
  assert.equal(redirectFor("ko", ["zh-CN"]), "ko/", "chose Korean on a Chinese browser");
  assert.equal(redirectFor("garbage", ["en-US"]), "en/", "an unknown stored value falls back to detection");
});

test("a custom supported set still works", () => {
  const few = ["zh", "en", "ja"];
  assert.equal(detect(["ja-JP", "en"], few), "ja");
  assert.equal(detect(["fr"], few), "en");
  assert.equal(pick("ko", ["en"], few), "en", "an unsupported stored value falls back to detection");
});
