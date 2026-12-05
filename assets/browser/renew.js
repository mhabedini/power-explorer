// After an update of Power Explorer the files of this extension are new, but the browser goes on with what it has read
// before, and shows the new menu to the old rest. So the extension looks for that, and starts itself anew.
"use strict";

(async () => {
  try {
    const { version } = await (await fetch(chrome.runtime.getURL("manifest.json"), { cache: "no-store" })).json();
    const { renewed, menu } = await chrome.storage.local.get(["renewed", "menu"]);
    if (version !== chrome.runtime.getManifest().version && renewed !== version) {
      // Once for each version, should the browser not take it.
      await chrome.storage.local.set({ renewed: version, menu: Boolean(globalThis.document) });
      chrome.runtime.reload();
    } else if (menu && !globalThis.document) {
      // The menu was open, and went away with the old one.
      await chrome.storage.local.remove("menu");
      await chrome.action.openPopup();
    }
  } catch {
    // It works on as it is.
  }
})();
