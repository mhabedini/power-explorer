// Goes down through a profile on Instagram for the user, as they would with the wheel, and shows in a corner how far it
// is. It asks Instagram for nothing itself: the page loads its posts, seen.js reads along, and each part goes to Windows
// Toolbox at once. It is in no hurry, works only while the tab is in front, and stops when Instagram does not want more.
"use strict";

// Each time anew, as the one from before an update of the extension can no longer speak to it.
globalThis.toolboxScroll = (() => {
  // How long the page has for the next posts, and how often nothing may come before that is the end.
  const PAUSE = 4000;
  const QUIET = 5;

  const text = (name, ...words) => chrome.i18n.getMessage(name, words);
  const sleep = (ms) => new Promise((go) => setTimeout(go, ms));

  // Styles are set one by one, as the page forbids sheets of others.
  function part(kind, styles, words = "") {
    const made = document.createElement(kind);
    Object.assign(made.style, styles);
    made.textContent = words;
    return made;
  }

  function box(onButton) {
    const dark = matchMedia("(prefers-color-scheme: dark)").matches;
    const [ground, ink, muted, edge] = dark ? ["#2b2b2b", "#ffffff", "#c5c5c5", "#454545"] : ["#f9f9f9", "#1a1a1a", "#5d5d5d", "#d5d5d5"];
    const host = part("div", { all: "initial", position: "fixed", insetInlineEnd: "24px", bottom: "24px", zIndex: "2147483647" });
    const card = part("div", {
      boxSizing: "border-box", width: "320px", padding: "16px", borderRadius: "8px", border: `1px solid ${edge}`, background: ground, color: ink,
      boxShadow: "0 8px 24px rgba(0, 0, 0, .28)", font: '14px/1.45 "Segoe UI Variable Text", "Segoe UI", sans-serif', textAlign: "start",
    });
    card.dir = chrome.i18n.getMessage("@@bidi_dir");
    const count = part("div", { fontSize: "18px", fontWeight: "600" }, text("scrollCount", "0"));
    const note = part("div", { color: muted, fontSize: "13px", margin: "4px 0 12px" }, text("scrollGoes"));
    note.setAttribute("role", "status");
    const button = part("button", { width: "100%", minHeight: "36px", border: "0", borderRadius: "5px", background: "#0067c0", color: "#ffffff", font: "inherit", cursor: "pointer" }, text("scrollStop"));
    button.type = "button";
    button.addEventListener("click", onButton);
    card.append(part("div", { color: muted, fontSize: "12px", marginBottom: "8px" }, text("name")), count, note, button);
    host.attachShadow({ mode: "closed" }).append(card);
    document.documentElement.append(host);
    return {
      count: (n) => { count.textContent = text("scrollCount", n.toLocaleString(chrome.i18n.getUILanguage())); },
      say: (name) => { if (note.textContent !== text(name)) note.textContent = text(name); },
      done: () => { button.textContent = text("scrollClose"); },
      close: () => host.remove(),
    };
  }

  return async (name) => {
    if (globalThis.toolboxScrolls) return;
    globalThis.toolboxScrolls = true;
    let [stop, over] = ["", false];
    const shown = box(() => {
      if (over) shown.close();
      else stop ||= "scrollStopped";
    });
    const here = location.pathname;
    const run = [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, "0")).join("");
    const hand = async (end) => {
      try {
        return await chrome.runtime.sendMessage({ gather: { name, run, end } });
      } catch {
        return null;
      }
    };
    const height = () => document.scrollingElement.scrollHeight;
    let [count, quiet] = [0, 0];

    while (!stop) {
      if (document.hidden) {
        shown.say("scrollWaits");
        await sleep(1000);
        continue;
      }
      shown.say("scrollGoes");
      const [before, tall] = [count, height()];
      scrollTo({ top: tall });
      for (let slept = 0; slept < PAUSE && !stop; slept += 250) await sleep(250);
      // Another page has other posts.
      if (location.pathname !== here) stop ||= "scrollStopped";
      const got = await hand(false);
      if (!got || got.lost) {
        stop = "scrollLost";
        break;
      }
      count = got.count;
      shown.count(count);
      if (got.refused) stop ||= "scrollRefused";
      quiet = count > before || height() > tall ? 0 : quiet + 1;
      // Some pages load more only when their end comes into sight anew.
      if (quiet > 0) scrollBy({ top: -innerHeight });
      if (quiet >= QUIET) stop ||= "scrollEnd";
    }

    if (stop !== "scrollLost") {
      let got;
      do got = await hand(true); while (got?.more && !got.lost);
      if (!got || got.lost) stop = "scrollLost";
      else if (got.count === 0) stop = "scrollNone";
    }
    [over, globalThis.toolboxScrolls] = [true, false];
    shown.say(stop);
    shown.done();
  };
})();
// What stands last goes back to the extension, and Firefox does not let a function through.
0;
