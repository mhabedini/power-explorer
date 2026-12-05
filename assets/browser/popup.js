"use strict";

const text = (name) => chrome.i18n.getMessage(name);
document.documentElement.dir = chrome.i18n.getMessage("@@bidi_dir");
document.documentElement.lang = chrome.i18n.getUILanguage();
for (const part of document.querySelectorAll("[data-text]")) part.textContent = text(part.dataset.text);

const [on, small, last] = ["on", "small", "last"].map((id) => document.getElementById(id));
chrome.storage.local.get({ on: true, small: false, last: null }).then((kept) => {
  [on.checked, small.checked] = [kept.on, kept.small];
  if (kept.last) {
    last.textContent = `${text("last")} ${kept.last.name ? `${kept.last.name}: ` : ""}${text(kept.last.what)}`;
    last.hidden = false;
  }
});
on.addEventListener("change", () => chrome.storage.local.set({ on: on.checked }));
small.addEventListener("change", () => chrome.storage.local.set({ small: small.checked }));

const page = document.getElementById("page");
async function open(button, tab, one) {
  button.disabled = true;
  const ask = { page: { id: tab.id, url: tab.url, title: tab.title, cookieStoreId: tab.cookieStoreId }, one };
  if (await chrome.runtime.sendMessage(ask).catch(() => false)) return window.close();
  button.disabled = false;
  state.textContent = text("missing");
}

// What the page plays. The names of files are seldom of use, but tell one from the other.
const size = (bytes) => (bytes >= 1 << 30 ? `${(bytes / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / (1 << 20)))} MB`);
// The same pages as in background.js.
const PAGE = /^https?:\/\/((www|m|music)\.)?(youtube\.com\/(watch\?|shorts\/|live\/|playlist\?)|youtu\.be\/|instagram\.com\/([\w.]+\/)?(p|reels?|tv)\/[\w-]+)/i;
chrome.tabs.query({ active: true, currentWindow: true }).then(async ([tab]) => {
  if (!tab || !/^https?:/i.test(tab.url || "")) return;
  // In the feed of Instagram it is the post in the middle of the window.
  if (PAGE.test(tab.url) || /^https:\/\/www\.instagram\.com\//i.test(tab.url)) {
    page.hidden = false;
    // The same names as in background.js.
    const name = tab.url.match(/^https:\/\/www\.instagram\.com\/([\w.]{1,30})\/?(?:reels\/?)?(?:[?#].*)?$/i)?.[1];
    const all = name && !/^(accounts|about|api|archive|direct|developer|explore|legal|p|reels?|stories|tv|web)$/i.test(name);
    if (all) {
      // It counts on while the user scrolls.
      const count = async () => {
        const seen = (await chrome.runtime.sendMessage({ profile: name, tab: { id: tab.id, url: tab.url } }).catch(() => 0)) || 0;
        page.textContent = chrome.i18n.getMessage("profile", [seen.toLocaleString(chrome.i18n.getUILanguage())]);
        page.disabled = seen === 0;
      };
      count();
      setInterval(count, 1000);
      document.getElementById("wait").hidden = false;
      page.classList.add("second");
      const whole = document.getElementById("all");
      whole.hidden = false;
      whole.addEventListener("click", async () => {
        whole.disabled = true;
        if (await chrome.runtime.sendMessage({ scroll: { id: tab.id, url: tab.url } }).catch(() => false)) return window.close();
        whole.disabled = false;
        state.textContent = text("reload");
      });
    }
    page.addEventListener("click", () => open(page, tab));
    return;
  }
  const all = (await chrome.runtime.sendMessage({ found: tab.id }).catch(() => null)) || [];
  document.getElementById("none").hidden = all.length > 0;
  document.getElementById("media").hidden = all.length === 0;
  for (const one of all) {
    const button = document.createElement("button");
    button.type = "button";
    button.title = one.link;
    const what = document.createElement("small");
    what.textContent = ` ${text(one.kind)}${one.size ? `, ${size(one.size)}` : ""}`;
    button.append(one.song || (one.made && text("nameless")) || decodeURIComponent(new URL(one.link).pathname.split("/").pop().replace(/%(?![0-9a-f]{2})/gi, "")) || one.link, what);
    button.addEventListener("click", () => open(button, tab, one));
    const row = document.createElement("li");
    row.append(button);
    document.getElementById("list").append(row);
  }
});

const state = document.getElementById("state");
chrome.runtime
  .sendNativeMessage("com.windowstoolbox.downloads", { hello: true })
  .then((answer) => { state.textContent = text(answer && answer.ok ? "ready" : "missing"); })
  .catch((why) => { state.textContent = `${text("missing")} (${why.message})`; });
