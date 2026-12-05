// Runs beside every page, and remembers the songs for which there is no link: those that the page puts together itself out
// of pieces, or keeps in its memory. All stays in the page and is forgotten with it, until someone asks for a download.
// Copy-protected sound is not kept.
"use strict";

(() => {
  if ("windowsToolboxSongs" in globalThis) return;
  const MOST = 48 << 20;
  const SMALL = 100 << 10;
  const MANY = 8;
  const PIECE = 3 << 20;
  // The newest last. `parts` are bytes, or one blob of the page.
  let songs = [];
  const players = new Set();
  const addresses = new Map();
  const buffers = new WeakMap();
  const secret = new WeakSet();

  const quiet = (act) => {
    try {
      return act();
    } catch {
      return undefined;
    }
  };
  const size = (song) => song.parts.reduce((sum, part) => sum + (part.size ?? part.byteLength), 0);
  const bytesOf = (data) => (ArrayBuffer.isView(data) ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength) : new Uint8Array(data));
  const nameNow = () => {
    const about = navigator.mediaSession?.metadata;
    return about?.title ? [about.artist, about.title].filter(Boolean).join(" - ").slice(0, 200) : "";
  };

  function begin(song) {
    songs.push({ id: [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, "0")).join(""), parts: [], name: "", length: 0, ...song });
    return songs.at(-1);
  }

  // The oldest go when there are too many, but not the one that plays.
  function tidy() {
    let all = songs.reduce((sum, song) => sum + size(song), 0);
    while (songs.length > 1 && (songs.length > MANY * 3 || all > MOST)) all -= size(songs.shift());
  }

  // What sound begins like.
  function isSound(bytes) {
    const at = (from, word) => [...word].every((letter, i) => bytes[from + i] === letter.charCodeAt(0));
    return at(0, "ID3") || at(0, "OggS") || at(0, "fLaC") || (at(0, "RIFF") && at(8, "WAVE")) || at(4, "ftyp") || (bytes[0] === 0xff && (bytes[1] & 0xe0) === 0xe0);
  }

  function hook(on, name, before, after) {
    const old = on?.[name];
    if (typeof old !== "function") return;
    on[name] = new Proxy(old, {
      apply(target, self, given) {
        const kept = before && quiet(() => before(self, given));
        const done = Reflect.apply(target, self, given);
        if (after) quiet(() => after(self, given, done, kept));
        return done;
      },
    });
  }

  // --- Players ---

  function meet(player) {
    if ([...players].some((one) => one.deref() === player)) return;
    for (const one of players) if (!one.deref()) players.delete(one);
    if (players.size < 200) players.add(new WeakRef(player));
    player.addEventListener("encrypted", () => {
      secret.add(player);
      const made = addresses.get(player.currentSrc);
      if (made) forget(made);
    });
  }
  hook(HTMLMediaElement.prototype, "play", meet);
  addEventListener("playing", (event) => event.target instanceof HTMLMediaElement && meet(event.target), true);

  // --- Files that the page keeps in its memory ---

  hook(URL, "createObjectURL", null, (_, [thing], link) => {
    if (thing instanceof Blob) {
      // The page may let go of it long before someone wants it.
      if (/^audio\//i.test(thing.type) && thing.size >= SMALL && thing.size <= MOST) {
        addresses.set(link, begin({ parts: [thing] }));
        tidy();
      }
    } else if (thing) {
      addresses.set(link, thing);
    }
    if (addresses.size > 200) addresses.delete(addresses.keys().next().value);
  });
  for (const kind of ["BaseAudioContext", "webkitAudioContext"]) {
    const on = globalThis[kind]?.prototype;
    if (!on || !Object.hasOwn(on, "decodeAudioData")) continue;
    // The bytes are gone afterwards, so they are copied before.
    hook(on, "decodeAudioData", (_, [data]) => {
      if (!(data?.byteLength >= SMALL && data.byteLength <= MOST)) return;
      const bytes = bytesOf(data);
      if (!isSound(bytes) || songs.some((song) => size(song) === bytes.length)) return;
      begin({ parts: [bytes.slice()] });
      tidy();
    });
  }

  // --- Songs that the page puts together out of pieces ---

  function forget(source) {
    const of = buffers.get(source);
    if (!of) return;
    of.off = true;
    songs = songs.filter((song) => song.source !== of);
  }

  hook(globalThis.MediaSource?.prototype, "addSourceBuffer", null, (source, [type], made) => {
    const of = buffers.get(source) || {};
    buffers.set(source, of);
    buffers.set(made, { of, source, type: String(type), seen: new Set() });
    // Films have their own ways, and would be far too much to keep.
    if (!/^audio\//i.test(type)) forget(source);
  });
  hook(globalThis.SourceBuffer?.prototype, "appendBuffer", (buffer, [data]) => {
    const { of, source, type, seen } = buffers.get(buffer) || {};
    if (!of || of.off || !data?.byteLength) return;
    const bytes = bytesOf(data);
    // The same piece comes again when someone jumps back.
    let mark = bytes.length;
    // Where a piece belongs stands at its beginning, so all of that is looked at.
    for (let i = 0, step = Math.max(1, bytes.length >> 10); i < bytes.length; i += i < 256 ? 1 : step) mark = (Math.imul(mark, 31) + bytes[i]) | 0;
    const starts = isSound(bytes) || (bytes[0] === 0x1a && bytes[1] === 0x45 && bytes[2] === 0xdf);
    const name = nameNow();
    let song = of.song;
    // Many players go on with the next song in the same place.
    if (!song || (starts && song.name && name && song.name !== name)) {
      of.song = song = begin({ source: of, pieces: true, type });
      seen.clear();
    }
    if (seen.has(mark)) return;
    seen.add(mark);
    song.parts.push(bytes.slice());
    song.name ||= name;
    if (Number.isFinite(source.duration)) song.length = source.duration;
    tidy();
  });

  // --- What someone asks for ---

  function list() {
    const links = [];
    const now = nameNow();
    let playing = null;
    for (const player of [...players].map((one) => one.deref()).filter(Boolean)) {
      const link = player.currentSrc || "";
      const isSoundOnly = !(player.videoWidth > 0);
      const plays = !player.paused && !player.ended;
      const made = addresses.get(link);
      const song = made?.parts ? made : buffers.get(made)?.song;
      if (song) {
        if (Number.isFinite(player.duration)) song.length = player.duration;
        if (plays) [playing, song.name] = [song, now || song.name];
      } else if (/^data:audio\//i.test(link) && link.length >= SMALL && !songs.some((one) => one.link === link)) {
        const [head, text] = [link.slice(0, link.indexOf(",")), link.slice(link.indexOf(",") + 1)];
        const letters = /;base64$/i.test(head) ? atob(text) : unescape(text);
        begin({ link, parts: [Uint8Array.from(letters, (letter) => letter.charCodeAt(0))], name: plays ? now : "" });
      } else if (/^https?:/i.test(link) && isSoundOnly && !secret.has(player)) {
        links.push({ link, name: plays || players.size === 1 ? now : "", plays, long: player.duration > 20 });
      }
    }
    const made = songs
      .filter((song) => size(song) >= SMALL)
      .slice(-MANY)
      .reverse()
      .sort((a, b) => (b === playing) - (a === playing))
      .map((song) => ({ id: song.id, size: size(song), name: song.name, pieces: Boolean(song.pieces), length: song.length || 0, plays: song === playing }));
    return { links, songs: made };
  }

  // A stretch of one song, as text.
  async function read(id, from) {
    const song = songs.find((one) => one.id === id);
    if (!song) return null;
    let at = 0;
    const found = [];
    for (const part of song.parts) {
      const long = part.size ?? part.byteLength;
      const [start, end] = [Math.max(from - at, 0), Math.min(from + PIECE - at, long)];
      if (start < end) found.push(part.slice(start, end));
      at += long;
    }
    const all = new Blob(found);
    if (all.size === 0) return "";
    return new Promise((done) => {
      const reader = new FileReader();
      reader.onload = () => done(reader.result.slice(reader.result.indexOf(",") + 1));
      reader.onerror = () => done(null);
      reader.readAsDataURL(all);
    });
  }

  Object.defineProperty(globalThis, "windowsToolboxSongs", { value: Object.assign((id, from) => (id ? read(id, from) : quiet(list)), { edition: 1 }) });
})();
