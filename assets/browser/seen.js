// Runs beside the page of Instagram, and remembers the posts that the page has shown: where their films and pictures lie.
// It asks Instagram for nothing. It only reads along when the page itself gets posts, as when someone scrolls. All stays
// in this page, and is forgotten with it.
"use strict";

(() => {
  const MANY = 5000;
  const posts = new Map();
  // The number of an account, and its name. Some lists tell only the number.
  const names = new Map();

  const points = (one) => (one.width || 0) * (one.height || 0);
  const file = ({ url, width, height }) => ({ url, width, height });
  const isFilm = (from) => from.media_type === 2 || from.video_versions?.length > 0;
  const hasAll = (from) => (isFilm(from) ? from.video_versions?.length > 0 : from.image_versions2?.candidates?.length > 0);
  const thing = (from) => {
    const pictures = [...(from.image_versions2?.candidates || [])].sort((a, b) => points(b) - points(a));
    const little = pictures.findLast((p) => p.width >= 240);
    const films = [...(from.video_versions || [])].sort((a, b) => points(b) - points(a));
    return {
      image_versions2: { candidates: [...new Set([pictures[0], little])].filter(Boolean).map(file) },
      video_versions: films.slice(0, 1).map(file),
    };
  };

  function note(from) {
    const parts = from.carousel_media || [];
    const people = [from.user, from.owner, ...(from.coauthor_producers || [])].filter(Boolean);
    for (const one of people) if (one.username) names.set(String(one.pk || one.id), one.username);
    const old = posts.get(from.code);
    const by = new Set([...(old?.by || []), ...people.map((one) => String(one.pk || one.id || one.username))]);
    // One that lacks a film is not taken for a picture.
    const whole = parts.length > 0 ? parts.every(hasAll) : from.media_type !== 8 && hasAll(from);
    if (!old && posts.size >= MANY) posts.delete(posts.keys().next().value);
    const post = !whole ? old?.post || null : {
      ...thing(from),
      code: from.code,
      user: { username: from.user?.username || from.owner?.username || old?.post?.user.username || "" },
      caption: { text: String(from.caption?.text || "").slice(0, 500) },
      carousel_media: parts.slice(0, 50).map(thing),
    };
    posts.set(from.code, { by, post });
  }

  function walk(all) {
    const left = [all];
    while (left.length > 0) {
      const one = left.pop();
      if (!one || typeof one !== "object") continue;
      if (typeof one.code === "string" && /^[\w-]{5,60}$/.test(one.code) && (one.user || one.owner) && (one.media_type || one.image_versions2)) note(one);
      for (const part of Object.values(one)) if (part && typeof part === "object") left.push(part);
    }
  }

  function read(text) {
    try {
      if (typeof text !== "string" || !text.includes('"code"')) return;
      try {
        walk(JSON.parse(text));
      } catch {
        // Some answers come as several, a line for each.
        for (const line of text.split("\n")) if (line.includes('"code"')) walk(JSON.parse(line));
      }
    } catch {
      // Not for us. The page must never notice.
    }
  }

  // Instagram does not want to be asked so much, or not without signing in.
  let refused = 0;
  const noteStatus = (status) => {
    if (status === 401 || status === 403 || status === 429) refused++;
  };
  const isAnswer = (link) => /^https:\/\/www\.instagram\.com\/(api\/|graphql)/.test(link || "");
  const send = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function (...words) {
    this.addEventListener("load", () => {
      if (!isAnswer(this.responseURL)) return;
      noteStatus(this.status);
      if (this.responseType === "" || this.responseType === "text") read(this.responseText);
      else if (this.responseType === "json") try { walk(this.response); } catch {}
    });
    return send.apply(this, words);
  };
  const ask = globalThis.fetch;
  globalThis.fetch = async function (...words) {
    const answer = await ask.apply(this, words);
    if (isAnswer(answer.url)) noteStatus(answer.status);
    if (isAnswer(answer.url)) answer.clone().text().then(read, () => {});
    return answer;
  };

  // What stood in the page from the start.
  const readScripts = new WeakSet();
  function readPage() {
    for (const one of document.querySelectorAll('script[type="application/json"]')) {
      if (readScripts.has(one)) continue;
      readScripts.add(one);
      read(one.textContent);
    }
  }
  addEventListener("DOMContentLoaded", readPage);

  // What was handed on already, for each time that a whole profile is gathered.
  const runs = new Map();

  // The extension asks here: for one post, or for those of a profile, the newest first. With a run it gets only those that
  // it has not taken yet, and at its end those too of which the page did not tell where the files lie.
  // The edition grows when what it answers changes, as pages keep the one that they were opened with.
  Object.defineProperty(globalThis, "windowsToolboxSeen", {
    value: Object.assign(({ code, profile, run, end, taken }) => {
      if (run && !runs.has(run)) runs.set(run, { codes: new Set(), refused });
      const before = runs.get(run);
      if (taken) return taken.forEach((one) => before.codes.add(one));
      readPage();
      if (run) {
        const fresh = globalThis.windowsToolboxSeen({ profile }).filter((one) => !before.codes.has(one.code));
        return { count: before.codes.size + fresh.length, refused: refused > before.refused, posts: fresh.filter((one) => one.post || end) };
      }
      if (code) return posts.get(code)?.post || null;
      const name = profile.toLowerCase();
      const letters = "-0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz";
      const order = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
      // The codes count up with time, in an order of letters of their own.
      const place = (one) => one.padStart(60, "A").replace(/[\w-]/g, (letter) => letters[order.indexOf(letter)]);
      return [...posts]
        .filter(([, one]) => [...one.by].some((id) => (names.get(id) || id).toLowerCase() === name))
        .map(([of, { post }]) => ({ code: of, post, at: place(of) }))
        .sort((a, b) => (a.at < b.at ? 1 : -1))
        .map(({ code: of, post }) => ({ code: of, post }));
    }, { edition: 2 }),
  });
})();
