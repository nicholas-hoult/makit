// Why this is tested on its own: a wrong pick sends English readers to a Chinese page (or the other way round) on
// their first visit, and a missing memory of a manual choice would bounce people back after they switch language.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

// Evaluate the file as a classic script (what the browser does), so a package.json "type" above it can not change how it loads.
const sandbox = { module: { exports: {} } };
vm.runInNewContext(readFileSync(new URL("./lang-pick.js", import.meta.url), "utf8"), sandbox);
const { detect, pick, shouldGoEnglish } = sandbox.module.exports;

test("first Chinese or English language decides, like the app", () => {
  assert.equal(detect(["zh-CN", "en-US"]), "zh");
  assert.equal(detect(["en-GB", "zh-CN"]), "en");
  assert.equal(detect(["fr-FR", "zh-TW", "en"]), "zh");
  assert.equal(detect(["ZH-hans"]), "zh");
});

test("neither Chinese nor English, or nothing at all, gets English", () => {
  assert.equal(detect(["fr-FR", "de"]), "en");
  assert.equal(detect([]), "en");
  assert.equal(detect(undefined), "en");
});

test("the Chinese home page sends English readers to /en/ on the first visit only", () => {
  assert.equal(shouldGoEnglish(null, ["en-US"]), true);
  assert.equal(shouldGoEnglish(null, ["zh-CN"]), false);
  assert.equal(shouldGoEnglish(null, []), true);
});

test("a remembered manual choice beats the browser language", () => {
  assert.equal(shouldGoEnglish("zh", ["en-US"]), false, "chose Chinese on an English browser");
  assert.equal(shouldGoEnglish("en", ["zh-CN"]), true, "chose English on a Chinese browser");
  assert.equal(shouldGoEnglish("garbage", ["en-US"]), true, "an unknown stored value falls back to detection");
});

test("the supported set can grow without changing the rule", () => {
  const seven = ["zh", "en", "ja", "ko", "es", "fr", "ar"];
  assert.equal(detect(["ja-JP", "en"], seven), "ja");
  assert.equal(detect(["pt-BR", "es-MX"], seven), "es");
  assert.equal(detect(["de"], seven), "en");
  assert.equal(pick("ko", ["en"], seven), "ko");
  assert.equal(pick("xx", ["fr"], seven), "fr", "an unsupported stored value falls back to detection");
});
