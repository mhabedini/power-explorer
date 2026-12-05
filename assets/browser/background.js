// Hands downloads to Power Explorer, which the browser starts for each message.
"use strict";

// UPDATE
// Firefox has no such worker, and brings its updates itself.
globalThis.importScripts?.("renew.js");
// END

const HOST = "com.windowstoolbox.downloads";
// Smaller files are here sooner than another program is asked.
const SMALL = 1 << 20;

async function toProgram(message) {
  try {
    const answer = await chrome.runtime.sendNativeMessage(HOST, message);
    return Boolean(answer && answer.ok);
  } catch {
    return false;
  }
}

function isWeb(link) {
  return /^https?:\/\//i.test(link || "");
}

// The page of a video or a post, which Power Explorer looks at itself.
const PAGE = /^https?:\/\/((www|m|music)\.)?(youtube\.com\/(watch\?|shorts\/|live\/|playlist\?)|youtu\.be\/|instagram\.com\/([\w.]+\/)?(p|reels?|tv)\/[\w-]+)/i;

// --- What the pages play ---

// Films, sound and streams that the pages of a tab have loaded. They stay in the memory of the browser, are forgotten
// with the page, and go nowhere until someone asks for a download.
const MANY = 40;
const LISTS = /^(application|audio)\/(vnd\.apple\.mpegurl|x-mpegurl|mpegurl|dash\+xml)/i;
const PIECE = /\.(ts|m4s|cmf[va]|aac|vtt|key|init)$/i;

function kindOf(type, path, whole) {
  if (LISTS.test(type) || /\.(m3u8|mpd)$/i.test(path)) return "stream";
  // Whole songs come like this too, and are far longer than a piece.
  if (/\.aac$/i.test(path) && whole > 1 << 20) return "sound";
  // Pieces of a stream are no films. The list of them stands for all.
  if (PIECE.test(path) || /mp2t|iso\.segment/i.test(type)) return "";
  if (/^video\//i.test(type) || /\.(mp4|webm|mkv|mov|m4v|flv|avi)$/i.test(path)) return "film";
  if (/^audio\//i.test(type) || /\.(mp3|m4a|ogg|opus|flac|wav)$/i.test(path)) return "sound";
  return "";
}

const keyOf = (tab) => `tab${tab}`;
// One after another, so that two at once do not forget each other.
let line = Promise.resolve();
function inLine(act) {
  line = line.then(act).catch(() => {});
  return line;
}

async function foundIn(tab) {
  const key = keyOf(tab);
  return (await chrome.storage.session.get({ [key]: [] }))[key];
}

// Some sites play a film in slices of one file, and write into the address which one: a slice alone is of no use.
function wholeOf(link) {
  const [front, words] = link.split("?");
  if (!words || !/\.(cdninstagram\.com|fbcdn\.net|googlevideo\.com)$/i.test(new URL(link).hostname)) return link;
  return `${front}?${words.split("&").filter((w) => !/^(bytestart|byteend|range|rn|rbuf)=/.test(w)).join("&")}`;
}

// Instagram and Facebook send the sound of a film by itself, and say so in a corner of the address.
function isSoundAlone(link) {
  try {
    return /audio/i.test(atob(decodeURIComponent(new URL(link).searchParams.get("efg") || "").replace(/-/g, "+").replace(/_/g, "/")));
  } catch {
    return false;
  }
}

function noteMedia(details) {
  if (details.tabId < 0 || details.incognito || !isWeb(details.url)) return;
  const head = (name) => details.responseHeaders?.find((h) => h.name.toLowerCase() === name)?.value || "";
  let path;
  try {
    path = new URL(details.url).pathname;
  } catch {
    return;
  }
  const type = head("content-type");
  const link = wholeOf(details.url);
  const sliced = link !== details.url;
  // "bytes 0-99/5000" tells the whole.
  const whole = sliced ? 0 : Number(head("content-range").split("/")[1]) || (details.statusCode === 206 ? 0 : Number(head("content-length")));
  let kind = details.statusCode < 400 && !/^(text\/html|image\/)/i.test(type) && kindOf(type, path, whole);
  if (kind === "film" && isSoundAlone(link)) kind = "sound";
  if (!kind) return;
  // Sounds of buttons and films of a second are of no use to anyone.
  if (kind !== "stream" && whole > 0 && whole < (kind === "film" ? 200 << 10 : 100 << 10)) return;
  const referer = details.documentUrl || details.originUrl || (details.initiator && details.initiator !== "null" ? `${details.initiator}/` : "");
  inLine(async () => {
    const all = await foundIn(details.tabId);
    if (all.length >= MANY || all.some((one) => one.link === link)) return;
    // The size of a list says nothing about its film.
    all.push({ link, kind, size: (kind !== "stream" && whole) || null, referer, at: Date.now() });
    await chrome.storage.session.set({ [keyOf(details.tabId)]: all });
  });
}

chrome.webRequest.onHeadersReceived.addListener(noteMedia, { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "object", "other"] }, ["responseHeaders"]);
chrome.tabs.onUpdated.addListener((tab, change) => {
  // A new page, but not a place within the same one.
  if (change.status === "loading" && change.url) inLine(() => chrome.storage.session.remove(keyOf(tab)));
});
chrome.tabs.onRemoved.addListener((tab) => inLine(() => chrome.storage.session.remove(keyOf(tab))));

// Whole films and lists of all qualities go first, as pages ask for them first.
function inOrder(all) {
  const rank = { stream: 0, film: 1, sound: 2 };
  return [...all].sort((a, b) => rank[a.kind] - rank[b.kind] || (b.size || 0) - (a.size || 0) || a.at - b.at).slice(0, 20);
}

// --- Songs without a link ---

// Runs in the page, and asks songs.js.
function askSongs(id, from) {
  return globalThis.windowsToolboxSongs?.(id, from) ?? null;
}

const MADE = "made:";

// Everything that a tab can give: what it has loaded, and the songs that it made itself, or that came out of the memory
// of the browser. What plays now goes first.
async function allIn(tab) {
  const found = inOrder(await foundIn(tab));
  let frames = [];
  try {
    frames = await chrome.scripting.executeScript({ target: { tabId: tab, allFrames: true }, world: "MAIN", func: askSongs, args: [null, 0] });
  } catch {
    // Some pages let nobody in.
  }
  const first = [];
  for (const { frameId, result } of frames) {
    for (const { link, name, plays, long } of result?.links || []) {
      let one = found.find((other) => other.link === link || other.link === wholeOf(link));
      if (!one && long) found.push((one = { link, kind: "sound", size: null, referer: "" }));
      if (!one) continue;
      one.song = name;
      if (plays && one.kind === "sound") first.push(one);
    }
    for (const song of result?.songs || []) {
      // The page got it from a link, and that is better.
      if (!song.pieces && found.some((other) => other.kind !== "stream" && other.size === song.size)) continue;
      // The list of a stream stands for its pieces.
      if (song.pieces && found.some((other) => other.kind === "stream")) continue;
      const one = { link: MADE + song.id, kind: "sound", size: song.size, referer: "", song: song.name, made: { frame: frameId, pieces: song.pieces, length: song.length } };
      found.push(one);
      if (song.plays) first.push(one);
    }
  }
  return [...first, ...found.filter((one) => !first.includes(one))].slice(0, 24);
}

// Gives the program the bytes of a song, a stretch after the other.
async function sendSong(tab, { link, made }) {
  const id = link.slice(MADE.length);
  const target = { tabId: tab, frameIds: [made.frame] };
  for (let from = 0; ; ) {
    const [done] = await chrome.scripting.executeScript({ target, world: "MAIN", func: askSongs, args: [id, from] });
    const text = done?.result;
    if (typeof text !== "string") return false;
    if (text === "") return from > 0;
    if (!(await toProgram({ part: { id, from, text } }))) return false;
    from += (text.length / 4) * 3 - (text.match(/=+$/)?.[0].length || 0);
  }
}

// Opens the small window of Power Explorer, with what was clicked first and what else the page has.
async function openWindow(tab, clicked, referer) {
  let others = (tab?.id >= 0 ? await allIn(tab.id) : []).filter((one) => one.link !== clicked?.link);
  // A post brings its own films, with their sound. What else Instagram has loaded belongs to other posts.
  if (/instagram\.com\//i.test(clicked?.link || "") && PAGE.test(clicked.link)) others = [];
  const things = [];
  for (const one of [clicked, ...others].filter(Boolean)) {
    if (one.made && !(await sendSong(tab.id, one).catch(() => false))) continue;
    // Nothing of the account goes along with a page of these.
    const plain = PAGE.test(one.link) || !isWeb(one.link);
    things.push({
      link: one.link,
      name: one.name || "",
      kind: one.kind || "",
      song: { name: one.song || "", pieces: Boolean(one.made?.pieces), length: one.made?.length || 0 },
      size: one.size || null,
      referer: plain ? "" : one.referer || (isWeb(referer) ? referer : ""),
      cookies: plain ? "" : await cookiesOf(one.link, tab?.cookieStoreId),
      agent: plain ? "" : navigator.userAgent,
      ...(PAGE.test(one.link) && { post: await postOf(one.link, tab) }),
    });
  }
  return toProgram({ page: { title: tab?.title || "", things } });
}

// The cookies are those the browser itself would send with this link.
async function cookiesOf(link, storeId) {
  if (!isWeb(link)) return "";
  try {
    const all = await chrome.cookies.getAll(storeId ? { url: link, storeId } : { url: link });
    return all.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

// Runs in a page of Instagram, and asks it for posts as the page itself does. What comes back is where the films and
// pictures of those posts lie. Cookies and passwords are not looked at.
async function askInstagram(path) {
  try {
    const answer = await fetch(`https://www.instagram.com/api/v1/${path}`, {
      headers: { "X-IG-App-ID": "936619743392459" },
      credentials: "include",
      signal: AbortSignal.timeout(15000),
    });
    if (!answer.ok) return null;
    const { items, more_available: more, next_max_id: next } = await answer.json();
    if (!Array.isArray(items)) return null;
    const points = (one) => (one.width || 0) * (one.height || 0);
    const file = ({ url, width, height }) => ({ url, width, height });
    const thing = (from) => {
      const pictures = [...(from.image_versions2?.candidates || [])].sort((a, b) => points(b) - points(a));
      const little = pictures.findLast((p) => p.width >= 240);
      const films = [...(from.video_versions || [])].sort((a, b) => points(b) - points(a));
      return {
        image_versions2: { candidates: [...new Set([pictures[0], little])].filter(Boolean).map(file) },
        video_versions: films.slice(0, 1).map(file),
      };
    };
    const posts = items.map((post) => ({
      ...thing(post),
      code: post.code || "",
      user: { username: post.user?.username || "" },
      caption: { text: (post.caption?.text || "").slice(0, 500) },
      carousel_media: (post.carousel_media || []).slice(0, 50).map(thing),
    }));
    return { posts, owner: String(items[0]?.user?.pk || items[0]?.user?.id || ""), next: more && next ? String(next) : "" };
  } catch {
    return null;
  }
}

async function inPage(tab, path) {
  try {
    const [done] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, func: askInstagram, args: [path] });
    return done?.result || null;
  } catch {
    return null;
  }
}

function isInstagram(tab) {
  return Boolean(tab?.id >= 0 && /^https:\/\/www\.instagram\.com\//i.test(tab.url || ""));
}

// What the one who is signed in here sees of a post. Without it, Power Explorer looks as a visitor.
async function postOf(link, tab) {
  const code = link.match(/instagram\.com\/(?:[\w.]+\/)?(?:p|reels?|tv)\/([\w-]+)/i)?.[1];
  if (!code || !isInstagram(tab)) return null;
  const seen = await seenIn(tab, { code });
  if (seen) return seen;
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  let id = 0n;
  // Links to private posts carry a key of 28 letters behind the code.
  for (const letter of code.length > 28 ? code.slice(0, -28) : code) id = id * 64n + BigInt(letters.indexOf(letter));
  return (await inPage(tab, `media/${id}/info/`))?.posts[0] || null;
}

// --- All posts of a profile ---

// Parts of Instagram that look like the name of someone.
const NO_NAMES = /^(accounts|about|api|archive|direct|developer|explore|legal|p|reels?|stories|tv|web)$/i;
const MOST_POSTS = 1000;
const PART = 200;

// The name of the one whose profile a link leads to.
function profileOf(link) {
  const name = (link || "").match(/^https?:\/\/(?:www\.)?instagram\.com\/([\w.]{1,30})\/?(?:reels\/?)?(?:[?#].*)?$/i)?.[1];
  return name && !NO_NAMES.test(name) ? name : "";
}

// Runs in the page, and asks seen.js what the page has shown.
function lookBack(what) {
  return globalThis.windowsToolboxSeen?.(what) ?? null;
}

async function seenIn(tab, what) {
  if (!isInstagram(tab)) return null;
  try {
    const [done] = await chrome.scripting.executeScript({ target: { tabId: tab.id }, world: "MAIN", func: lookBack, args: [what] });
    return done?.result || null;
  } catch {
    return null;
  }
}

// The posts that the user has scrolled past. Instagram is not asked for more.
async function openProfile(tab, name) {
  const seen = (await seenIn(tab, { profile: name })) || [];
  const things = seen.slice(0, MOST_POSTS).map(({ code, post }) => ({ link: `https://www.instagram.com/p/${code}/`, post }));
  return toProgram({ page: { title: name, profile: true, things } });
}

// Hands on what the page has shown since the last time, while scroll.js goes through a profile. The program takes a part
// after the other, so the files are fetched while the page still scrolls.
async function gather(tab, { name, run, end }) {
  const seen = await seenIn(tab, { profile: name, run, end });
  if (!seen) return null;
  const { count, refused } = seen;
  const posts = seen.posts.slice(0, PART);
  if (posts.length > 0 || end) {
    const things = posts.map(({ code, post }) => ({ link: `https://www.instagram.com/p/${code}/`, post }));
    const more = !end || posts.length < seen.posts.length;
    if (!(await toProgram({ page: { title: name, profile: true, run, more, things } }))) return { count, refused, lost: true };
    await seenIn(tab, { run, taken: posts.map((one) => one.code) });
    return { count, refused, more };
  }
  return { count, refused, more: true };
}

// Whether seen.js reads along in the page, and is as new as this. It is not when the page was opened before the extension.
async function isRead(tab) {
  const target = { tabId: tab.id };
  const [done] = await chrome.scripting.executeScript({ target, world: "MAIN", func: () => globalThis.windowsToolboxSeen?.edition ?? 0 });
  return done?.result === 2;
}

// Opens the page anew, and waits until it stands.
async function openAnew(tab) {
  await chrome.tabs.reload(tab.id);
  for (let waited = 0; waited < 30; waited++) {
    await new Promise((go) => setTimeout(go, 1000));
    if ((await chrome.tabs.get(tab.id)).status === "complete") return;
  }
}

async function scrollThrough(tab, name) {
  const target = { tabId: tab.id };
  const go = async () => {
    await chrome.scripting.executeScript({ target, files: ["scroll.js"] });
    await chrome.scripting.executeScript({ target, func: (who) => void globalThis.toolboxScroll(who), args: [name] });
  };
  try {
    if (await isRead(tab)) await go();
    else openAnew(tab).then(go).catch(() => {});
    return true;
  } catch {
    return false;
  }
}

async function handOver(link, more = {}) {
  // Nothing of the account goes along with such a page.
  if (PAGE.test(link)) {
    const post = await postOf(link, more.tab);
    return toProgram({ link, name: "", referer: "", cookies: "", agent: "", ...(post && { post }) });
  }
  return toProgram({
    link,
    name: more.name || "",
    referer: isWeb(more.referer) ? more.referer : "",
    cookies: await cookiesOf(link, more.storeId),
    agent: isWeb(link) ? navigator.userAgent : "",
  });
}

// Why a download stays with the browser, or nothing when it can go.
function staysFor(item, { on, small }) {
  const known = item.fileSize > 0 ? item.fileSize : item.totalBytes;
  if (!on) return "off";
  if (!isWeb(item.finalUrl || item.url)) return "made";
  if (item.byExtensionId) return "other";
  if (item.state === "complete" || (!small && known > 0 && known < SMALL)) return "small";
  return "";
}

// The menu of the extension tells what became of the last download. Those of private windows are
// not written down.
let clearing;
async function tell(what, item) {
  const name = (item.filename || "").split(/[\\/]/).pop();
  const good = what === "taken";
  try {
    await chrome.storage.local.set({ last: { what, name } });
    await chrome.action.setBadgeBackgroundColor({ color: good ? "#0f7b0f" : "#8a8a8a" });
    await chrome.action.setBadgeText({ text: good ? "✓" : what === "silent" ? "!" : "–" });
    clearTimeout(clearing);
    clearing = setTimeout(() => chrome.action.setBadgeText({ text: "" }), 6000);
  } catch {
    // It is only a sign.
  }
}

function options() {
  return chrome.storage.local.get({ on: true, small: false });
}

// When the program does not take it, the browser goes on as if nothing had been.
async function takeOver(item) {
  const link = item.finalUrl || item.url;
  const name = (item.filename || "").split(/[\\/]/).pop();
  const stays = staysFor(item, await options());
  const taken = !stays && (await handOver(link, { name, referer: item.referrer, storeId: item.cookieStoreId }));
  tell(stays || (taken ? "taken" : "silent"), item);
  if (!taken) return;
  try {
    await chrome.downloads.cancel(item.id);
  } catch {
    // It ended by itself meanwhile.
  }
  await chrome.downloads.erase({ id: item.id }).catch(() => {});
}

if (chrome.downloads.onDeterminingFilename) {
  // The browser waits here for the name of the file, so nothing is fetched twice.
  chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
    if (item.incognito) return false;
    takeOver(item).finally(() => suggest());
    return true;
  });
} else {
  // Firefox does not wait. A moment later it knows the size, and what was small is already here.
  chrome.downloads.onCreated.addListener(async (made) => {
    if (made.incognito) return;
    await new Promise((go) => setTimeout(go, 300));
    const [item] = await chrome.downloads.search({ id: made.id });
    if (item && (item.state === "complete" || (item.state === "in_progress" && !item.error))) await takeOver(item);
  });
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    // Everywhere, as many players lie under something else, or have no address of their own.
    chrome.contextMenus.create({
      id: "download",
      title: chrome.i18n.getMessage("menu"),
      contexts: ["page", "frame", "selection", "link", "image", "video", "audio"],
      documentUrlPatterns: ["http://*/*", "https://*/*"],
    });
  });
});

// The menu of the extension asks what there is, and for one of it.
chrome.runtime.onMessage.addListener((message, from, answer) => {
  // From scroll.js in the page itself.
  if (message.gather) {
    gather(from.tab, message.gather).then(answer);
    return true;
  }
  if (message.scroll) {
    const name = profileOf(message.scroll.url);
    (name && isInstagram(message.scroll) ? scrollThrough(message.scroll, name) : Promise.resolve(false)).then(answer);
    return true;
  }
  if (message.found) {
    allIn(message.found).then(answer);
    return true;
  }
  if (message.profile) {
    seenIn(message.tab, { profile: message.profile }).then((all) => answer(all?.length || 0));
    return true;
  }
  if (message.page) {
    const link = message.page.url || "";
    const name = !message.one && profileOf(link);
    if (name) {
      openProfile(message.page, name).then(answer);
      return true;
    }
    const post = async () => (PAGE.test(link) ? { link } : /^https:\/\/www\.instagram\.com\//i.test(link) ? await under({}, message.page, false) : null);
    (async () => openWindow(message.page, message.one || (await post()), link))().then(answer);
    return true;
  }
  return false;
});

// Runs in the page, and finds what lies under the mouse: the post of Instagram, or a picture or film below something
// that the browser takes for the page.
function lookUnder(clicked) {
  const { at, x, y } = (clicked && globalThis.toolboxClick) || {};
  if (/(^|\.)instagram\.com$/.test(location.hostname)) {
    const POST = /instagram\.com\/(?:[\w.]+\/)?(p|reels?|tv)\/([\w-]+)/i;
    const far = (part) => Math.abs((part.getBoundingClientRect().top + part.getBoundingClientRect().bottom - innerHeight) / 2);
    const find = (start) => {
      for (let part = start?.isConnected ? start : null; part && part !== document.body; part = part.parentElement) {
        const links = [part, ...part.querySelectorAll("a[href]")].filter((a) => POST.test(a.href || ""));
        const posts = new Map(links.map((a) => [a.href.match(POST)[2], a]));
        if (posts.size === 0) continue;
        // One that tells its time is the post itself. Several are a list, and the click was beside them.
        const one = posts.size === 1 ? links[0] : part.closest("article") && links.find((a) => a.querySelector("time"));
        if (!one) return null;
        const [, kind, code] = one.href.match(POST);
        return { link: `https://www.instagram.com/${kind}/${code}/`, post: true };
      }
      return null;
    };
    // Beside all posts it is the one in the middle of the window.
    return find(at) || find([...document.querySelectorAll("article")].sort((a, b) => far(a) - far(b))[0]);
  }
  if (!at) return null;
  for (const part of document.elementsFromPoint(x, y)) {
    const link = part.currentSrc || (part.localName === "img" && part.src) || "";
    if (!/^https?:/i.test(link)) continue;
    if (part.localName === "video") return { link, kind: "film" };
    if (part.localName === "img" && part.width >= 100 && part.height >= 100) return { link, kind: "" };
  }
  return null;
}

async function under(info, tab, clicked = true) {
  if (!(tab?.id >= 0)) return null;
  try {
    const [done] = await chrome.scripting.executeScript({ target: { tabId: tab.id, frameIds: [info.frameId || 0] }, func: lookUnder, args: [clicked] });
    return done?.result || null;
  } catch {
    return null;
  }
}

// What a click means: a link or picture, the video under the mouse, or all that the page plays.
function clickedOn(info, tab) {
  const here = tab?.url || info.pageUrl || "";
  if (PAGE.test(here) && !info.linkUrl && info.mediaType !== "image") return { link: here };
  const kind = info.mediaType === "video" ? "film" : info.mediaType === "audio" ? "sound" : "";
  // A video goes before the link that it lies in.
  const link = [kind && info.srcUrl, info.linkUrl, info.srcUrl].find((one) => isWeb(one) || /^magnet:/i.test(one || ""));
  // A page often links to itself with its players.
  if (!link || (link !== info.srcUrl && link.split("#")[0] === here.split("#")[0])) return null;
  return { link, kind: kind && link === info.srcUrl ? kind : "" };
}

async function chosen(info, tab) {
  const below = await under(info, tab);
  let clicked = below?.post ? below : clickedOn(info, tab);
  // What the page plays is more than a picture that lies there.
  if (!clicked && below && (below.kind || (await allIn(tab.id)).length === 0)) clicked = below;
  // Beside the posts of a profile, or on a link to one, it is all of them.
  const name = !below?.post && (profileOf(info.linkUrl) || (!clicked && profileOf(tab?.url)));
  const taken = name && isInstagram(tab) ? await openProfile(tab, name) : await openWindow(tab, clicked, info.frameUrl || info.pageUrl);
  if (!taken && tab?.id >= 0) {
    await chrome.action.setBadgeText({ tabId: tab.id, text: "!" });
    await chrome.action.setTitle({ tabId: tab.id, title: chrome.i18n.getMessage("missing") });
  }
}

chrome.contextMenus.onClicked.addListener(chosen);
