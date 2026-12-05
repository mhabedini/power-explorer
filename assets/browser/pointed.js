// Remembers where the menu was opened, as many pages lay something invisible over their pictures and players, and the
// browser then tells of neither. It stays in this page, and is looked at only when the download is chosen.
"use strict";

addEventListener("contextmenu", (click) => {
  globalThis.toolboxClick = { at: click.composedPath()[0], x: click.clientX, y: click.clientY };
}, { capture: true, passive: true });
