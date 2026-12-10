// Which language the site should open in. Same rule as the app: the first browser language that the site has a
// page for decides, and nothing matching falls back to English. A language the reader chose by hand (remembered
// under `makit-lang`) beats the browser setting. Chinese is the site root, every other language lives in /<code>/.
// Works as a plain <script> (sets window.makitLang) and as a CommonJS module for the node tests.
(function (root) {
  var DEFAULT_SUPPORTED = ["zh", "en", "ja", "ko", "es", "fr", "pt", "de", "ar"];

  function detect(languages, supported) {
    var list = supported || DEFAULT_SUPPORTED;
    for (var i = 0; i < (languages || []).length; i++) {
      var tag = String(languages[i]).toLowerCase();
      for (var j = 0; j < list.length; j++) {
        if (tag === list[j] || tag.indexOf(list[j] + "-") === 0 || tag.indexOf(list[j] + "_") === 0) return list[j];
      }
    }
    return "en";
  }

  function pick(stored, languages, supported) {
    var list = supported || DEFAULT_SUPPORTED;
    if (stored && list.indexOf(stored) >= 0) return stored;
    return detect(languages, list);
  }

  // The Chinese home page is the site root: only readers of another language need to be sent elsewhere.
  // Returns the folder to go to ("en/", "ja/", ...) or null when the root page is the right one.
  function redirectFor(stored, languages, supported) {
    var code = pick(stored, languages, supported);
    return code === "zh" ? null : code + "/";
  }

  var api = { detect: detect, pick: pick, redirectFor: redirectFor, SUPPORTED: DEFAULT_SUPPORTED };
  if (typeof module !== "undefined" && module.exports) module.exports = api;
  else root.makitLang = api;
})(typeof window !== "undefined" ? window : globalThis);
