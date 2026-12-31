// The music of the film, made by code like its pictures: 120 beats a minute, so a bar is two seconds and every new tab lands on a beat.
const RATE = 48000;
// It is made in pieces of four seconds, each with the time its last notes need to fade, and these are added up: all at once would take minutes.
async function piece(from, long, tail) {
  const x = new OfflineAudioContext(2, RATE * (long + tail), RATE), beat = .5, only = f => (t, ...rest) => { if (t >= from && t < from + long) f(t - from, ...rest); };
  const gain = (v, to) => { const g = x.createGain(); g.gain.value = v; g.connect(to); return g; };
  const all = gain(.8, x.destination), music = gain(1.75, all), pump = gain(1, music), drums = gain(.62, all), sounds = gain(.8, all);
  // A room for the notes, and an echo.
  const random = seed => () => (seed = (seed * 16807) % 2147483647) / 2147483647, chance = random(7), dice = random(99);
  const noise = x.createBuffer(1, RATE * 2, RATE); { const d = noise.getChannelData(0); for (let i = 0; i < d.length; i++) d[i] = chance() * 2 - 1; }
  const room = x.createConvolver(), hall = x.createBuffer(2, RATE * 2.4, RATE); for (let k = 0; k < 2; k++) { const d = hall.getChannelData(k); let low = 0; for (let i = 0; i < d.length; i++) { low += (chance() * 2 - 1 - low) * .45; d[i] = low * (1 - i / d.length) ** 3.2; } } room.buffer = hall; room.connect(gain(.55, all)); const wet = gain(1, room);
  const echo = x.createDelay(1), again = gain(.34, echo); echo.delayTime.value = .375; const echoTone = x.createBiquadFilter(); echoTone.type = 'lowpass'; echoTone.frequency.value = 3200; echo.connect(echoTone); echoTone.connect(again); echoTone.connect(gain(.5, all)); echoTone.connect(gain(.2, room)); const toEcho = gain(1, echo);
  const hz = n => 440 * 2 ** ((n - 69) / 12);
  const pan = (p, to) => { const s = x.createStereoPanner(); s.pan.value = p; s.connect(to); return s; };
  const tone = (type, f, t, long, to, detune = 0) => { const o = x.createOscillator(); o.type = type; o.frequency.setValueAtTime(f, t); o.detune.value = detune; o.connect(to); o.start(t); o.stop(t + long); return o; };
  const hiss = (t, long, to, kind, f, q = 1) => { const s = x.createBufferSource(), b = x.createBiquadFilter(); s.buffer = noise; s.loop = true; b.type = kind; b.frequency.setValueAtTime(f, t); b.Q.value = q; s.connect(b); b.connect(to); s.start(t, chance() * 1.5); s.stop(t + long); return b; };
  const shape = (t, up, top, fall, to) => { const g = x.createGain(); g.gain.setValueAtTime(0.0001, t); g.gain.linearRampToValueAtTime(top, t + up); g.gain.exponentialRampToValueAtTime(.0001, t + up + fall); g.connect(to); return g; };

  // --- Instruments ---
  const pluck = only((t, n, v = .2, p = 0, long = .42, bright = 1) => { const f = x.createBiquadFilter(), g = shape(t, .004, v, long, pan(p, pump)), f0 = hz(n); f.type = 'lowpass'; f.Q.value = 2; f.frequency.setValueAtTime(Math.min(9000, f0 * 9 * bright), t); f.frequency.exponentialRampToValueAtTime(f0 * 1.6, t + long * .7); f.connect(g); g.connect(gain(.35, toEcho)); g.connect(gain(.3, wet)); tone('triangle', f0, t, long + .1, f); tone('sawtooth', f0, t, long + .1, gain(.32, f), 6); });
  const bell = only((t, n, v = .12, p = 0) => { const g = shape(t, .003, v, 1.3, pan(p, all)); g.connect(gain(.5, wet)); tone('sine', hz(n), t, 1.4, g); const h = shape(t, .002, v * .5, .35, g); tone('sine', hz(n) * 3.01, t, .5, h); });
  const chord = only((t, notes, long, v = .05, open = 1500) => { const f = x.createBiquadFilter(), g = x.createGain(); f.type = 'lowpass'; f.frequency.setValueAtTime(open * .55, t); f.frequency.linearRampToValueAtTime(open, t + long * .6); f.Q.value = .8; g.gain.setValueAtTime(.0001, t); g.gain.linearRampToValueAtTime(v, t + .06); g.gain.setValueAtTime(v, t + long - .12); g.gain.linearRampToValueAtTime(.0001, t + long + .12); f.connect(g); g.connect(pump); g.connect(gain(.4, wet)); notes.forEach((n, i) => [-9, 8].forEach((d, k) => tone('sawtooth', hz(n), t, long + .2, pan((k ? .5 : -.5) * (i % 2 ? 1 : .6), f), d))); });
  const bass = only((t, n, long = .22, v = .34) => { const f = x.createBiquadFilter(), g = shape(t, .006, v, long, pump); f.type = 'lowpass'; f.frequency.setValueAtTime(900, t); f.frequency.exponentialRampToValueAtTime(170, t + long); f.Q.value = 4; f.connect(g); tone('sawtooth', hz(n), t, long + .1, gain(.5, f)); tone('sine', hz(n), t, long + .1, g); });
  const kick = only((t, v = .95) => { const g = shape(t, .002, v, .3, drums), o = tone('sine', 165, t, .4, g); o.frequency.exponentialRampToValueAtTime(46, t + .11); hiss(t, .03, shape(t, .001, v * .25, .02, drums), 'highpass', 3000); pump.gain.setValueAtTime(.42, t); pump.gain.linearRampToValueAtTime(1, t + .3); });
  const clap = only((t, v = .4) => { for (const d of [0, .011, .024]) hiss(t + d, .2, shape(t + d, .001, v * (d ? .8 : .5), d === .024 ? .16 : .02, drums), 'bandpass', 1750, .9); hiss(t, .12, shape(t, .001, v * .3, .1, wet), 'bandpass', 1900, .8); });
  const hat = only((t, v = .1, long = .04) => hiss(t, long + .05, shape(t, .001, v, long, pan(.18, drums)), 'highpass', 8200));
  const crash = only((t, v = .28) => { hiss(t, 2.2, shape(t, .002, v, 1.9, drums), 'highpass', 5200); hiss(t, 1.2, shape(t, .002, v * .5, .9, wet), 'bandpass', 3000, .5); });
  const boom = only((t, v = .7) => { const g = shape(t, .004, v, 1.1, drums), o = tone('sine', 92, t, 1.3, g); o.frequency.exponentialRampToValueAtTime(34, t + .7); });
  const rise = only((t, long, v = .16) => { const g = x.createGain(); g.gain.setValueAtTime(.0001, t); g.gain.exponentialRampToValueAtTime(v, t + long); g.gain.linearRampToValueAtTime(.0001, t + long + .02); g.connect(all); const b = hiss(t, long + .05, g, 'bandpass', 500, 1.4); b.frequency.exponentialRampToValueAtTime(7500, t + long); });
  const roll = only((t, long, v = .22) => { let q = t; while (q < t + long - .01) { const k = (q - t) / long; hiss(q, .1, shape(q, .001, v * (.25 + .75 * k), .06, drums), 'bandpass', 2300, .7); q += k < .5 ? .125 : .0625; } });

  // --- Sounds of the pictures ---
  const pop = only((t, n = 0, v = .3) => { const g = shape(t, .003, v, .1, sounds), o = tone('sine', 330 * 2 ** (n / 12), t, .16, g); o.frequency.exponentialRampToValueAtTime(1050 * 2 ** (n / 12), t + .06); });
  const whoosh = only((t, v = .3, up = true) => { const g = x.createGain(); g.gain.setValueAtTime(.0001, t); g.gain.linearRampToValueAtTime(v, t + .16); g.gain.exponentialRampToValueAtTime(.0001, t + .5); g.connect(sounds); g.connect(gain(.25, wet)); const b = hiss(t, .55, g, 'bandpass', up ? 500 : 3800, 1.1); b.frequency.exponentialRampToValueAtTime(up ? 4200 : 400, t + .42); });
  const tap = only((t, v = .3) => { hiss(t, .05, shape(t, .001, v, .022, pan(chance() * .5 - .25, sounds)), 'bandpass', 2600 + chance() * 1500, 1.6); tone('sine', 190 + chance() * 50, t, .05, shape(t, .001, v * .45, .03, sounds)); });
  const clank = only((t, v = .5) => { for (const f of [310, 523, 811, 1240]) tone('square', f, t, .16, shape(t, .001, v * .09, .1, sounds)); tone('sine', 120, t, .2, shape(t, .002, v, .14, sounds)); hiss(t, .06, shape(t, .001, v * .5, .04, sounds), 'bandpass', 2200, 1); });
  const engines = only(t => { const g = x.createGain(); g.gain.setValueAtTime(.0001, t); g.gain.linearRampToValueAtTime(.55, t + .16); g.gain.linearRampToValueAtTime(.8, t + .58); g.gain.exponentialRampToValueAtTime(.001, t + 1.86); g.connect(sounds); hiss(t, 1.9, g, 'lowpass', 620, .8); });
  const crackle = only((t, v) => hiss(t, .02, shape(t, .0008, v, .006, sounds), 'bandpass', 3400, .8)), needle = only(t => hiss(t, .3, shape(t, .1, .22, .1, sounds), 'bandpass', 1500, 2)), zip = only((t, i) => hiss(t, .03, shape(t, .001, .24, .014, sounds), 'bandpass', 1500 + i * 110, 3));
  const broken = only(t => { const o = tone('sawtooth', 330, t, .8, shape(t, .004, .4, .7, sounds)); o.frequency.exponentialRampToValueAtTime(38, t + .55); }), beep = only(t => tone('sine', 220, t, .1, shape(t, .004, .16, .07, sounds)));
  const slip = only(t => { const o = tone('sine', 900, t, .5, shape(t, .01, .22, .4, sounds)); o.frequency.exponentialRampToValueAtTime(240, t + .36); const l = t + .38, b = tone('triangle', 190, l, .7, shape(l, .004, .3, .6, sounds)); tone('sine', 9, l, .7, gain(60, b.frequency)); });
  const end = only(t => { const g = x.createGain(); g.gain.setValueAtTime(.06, t); g.gain.exponentialRampToValueAtTime(.02, t + 2); g.connect(all); g.connect(gain(.5, wet)); const f = x.createBiquadFilter(); f.type = 'lowpass'; f.frequency.setValueAtTime(2600, t); f.frequency.exponentialRampToValueAtTime(500, t + 1.9); f.connect(g); [38, 50, 57, 62, 66].forEach(n => [-8, 7].forEach(d => tone('sawtooth', hz(n), t, 2, f, d))); });

  // --- The notes. G, D, A and B minor, two seconds each ---
  const PATH = [{ root: 43, notes: [59, 62, 66, 69] }, { root: 42, notes: [57, 62, 66, 69] }, { root: 45, notes: [57, 61, 64, 69] }, { root: 47, notes: [57, 62, 66, 71] }];
  const bar = i => PATH[((i % 4) + 4) % 4], TUNE = [[78, 0], [81, .75], [78, 1.25], [76, 1.5], [78, 2], [74, 2.75], [76, 3.25], [73, 4], [76, 4.75], [81, 5.25], [78, 5.5], [76, 6], [74, 6.5], [71, 7], [74, 7.5]];
  const groove = (from, to, { kicks = 1, claps = 1, hats = 1, low = 1, soft = 1, run = 1, open = 1700, ahead = 0 } = {}) => {
    for (let b = Math.round(from / beat); b < Math.round(to / beat); b++) {
      const t = b * beat, i = Math.floor(t / 2), p = bar(i + ahead), q = b % 4; if (kicks) kick(t); if (claps && q % 2) clap(t); if (hats) { hat(t + .25, .13 * hats, .07); hat(t + .125, .05 * hats); hat(t + .375, .05 * hats); }
      if (low) { bass(t + .25, p.root, .2, .36 * low); if (q === 3) bass(t + .375, p.root + 12, .12, .22 * low); if (!kicks) bass(t, p.root, .3, .3 * low); }
      if (soft && (q === 0 || t === from)) chord(t, p.notes, Math.min(to - t, 2 - (t % 2)), .042 * soft, open);
      if (run) for (let s = 0; s < 4; s++) { const n = p.notes[(b * 4 + s) * 3 % 4] + (s % 3 ? 12 : 24); pluck(t + s * .125, n, .06 * run * (s % 2 ? .7 : 1), (s % 2 ? .45 : -.45), .2, .8); }
    }
  };
  const tune = (from, v = .13, part = TUNE, to = 1e9) => part.forEach(([n, d]) => { if (from + d < to) { pluck(from + d, n, v, .05, .5, 1.1); bell(from + d, n + 12, v * .3, .2); } });

  // 0 to 8 seconds: one program after the other, all into one folder, and the engines.
  [[62, 66], [64, 69], [66, 71], [69, 73]].forEach(([a, b], i) => { pluck(i, a, .3); pluck(i, b - 12, .2, -.3); pluck(i + .5, a + 12, .16, .3); pluck(i + .75, b, .13, .4); pop(i, i * 2); bass(i, [43, 42, 45, 47][i], .5, .26); hat(i + .5, .07); });
  ORDER.slice(4).forEach((_, i) => { pluck(4 + i * .125, [62, 64, 66, 69, 71, 74, 76, 78][i], .2, i / 5 - .7, .3); pop(4 + i * .125, i, .2); }); chord(4, [50, 57, 62], 1, .03, 900);
  bell(5, 74, .2); bell(5.02, 81, .12); ORDER.forEach((_, i) => { whoosh(flyAt(i) - .02, .1, false); pop(flyAt(i) + .47, 9 - i * .7, .22); });
  boom(6.05, .5); rise(6.1, 1.85, .2); roll(7, .95, .2); clank(6.98); engines(7.44);
  chord(6, [50, 57, 62], 1.9, .025, 700);
  // 8 to 22: full of go. A new tab comes with a rush of air.
  crash(8); boom(8, .8); groove(8, 22); tune(8, .14, TUNE, 16); tune(16, .12, TUNE, 22);
  for (const id of ['files', 'video', 'music', 'island', 'search', 'downloads', 'archives', 'viewer', 'walls', 'big', 'copies', 'check', 'facts']) { whoosh(T[id] - .16, .34); pop(T[id], 4, .22); }
  tap(11.98, .6); tap(13.55, .6); tap(14.12, .9); pop(19.1, 3); pop(19.35, 6);
  // 22 to 26: the record. First alone with its crackle, then with everything.
  chord(22, bar(11).notes.map(n => n), 2, .05, 1100); chord(24, bar(12).notes, 2, .05, 1900); for (let i = 0; i < 46; i++) crackle(22 + i * .045 + dice() * .04, .05 + dice() * .1);
  [[78, 0], [81, .5], [83, 1], [81, 1.5]].forEach(([n, d]) => { pluck(22 + d, n - 12, .2, -.1, .8, .7); bell(22 + d, n, .07); }); for (let i = 0; i < 4; i++) { bass(22 + i * .5, 47, .4, .3); if (i % 2) clap(22 + i * .5, .2); } needle(23.86);
  groove(24, 30); tune(24, .13, TUNE, 30); for (const s of [.35, .95, 1.95, 2.6, 3.3]) pop(26 + s, s * 2, .22); bell(27.95, 86, .13); bell(28.07, 90, .11);
  // 30 to 34: the keys of the search lead.
  groove(30, 34, { kicks: 0, claps: 0, hats: .8, low: .7, run: .5, open: 1000 }); clap(31, .25); clap(33, .25); for (let i = 0; i < 2; i++) tap(30.5 + i * .02, .9); for (let i = 0; i < 7; i++) tap(30.94 + (i + 1) * .0625, .55); for (let i = 0; i < 10; i++) tap(32.44 + (i + 1) * .0625, .55); bell(31.25, 81, .1); bell(33.1, 78, .13); bell(33.1, 85, .1); rise(33, .98, .12);
  // 34 to 38: the connection breaks, the music stops, and both go on where they were.
  crash(34, .2); groove(34, 36); tune(34, .12, TUNE, 36); broken(36); beep(36.5); beep(36.75);
  crash(37, .16); groove(37, 38); bell(37.7, 81, .16); bell(37.8, 88, .14);
  // 38 to 51: faster and fuller.
  groove(38, 46, { hats: 1.2 }); tune(40, .13, TUNE, 46); for (let i = 0; i < 24; i++) zip(38.65 + i * .031, i); FLY.forEach((_, i) => pop(39.22 + i * .07, i * 2, .26)); KINDS.forEach((_, i) => { whoosh(41.14 + i * .44, .16); }); VIEWS.forEach((_, i) => i && whoosh(43.86 + i * .5, .2));
  crash(46, .2); groove(46, 51, { hats: 1.4 }); tune(46, .13, TUNE, 50.9); rise(49.4, 1.55, .2); roll(50, 1, .2);
  // 51 to 54: a breath, with a crab.
  crash(51, .22); chord(51, [59, 62, 66, 69], 1, .045, 1300); chord(52, [57, 62, 66, 69], 1, .045, 1500); chord(53, [57, 61, 64, 69], 1, .05, 2000); [43, 42, 45].forEach((n, i) => bass(51 + i, n, .8, .36)); [.2, .7, 1.2, 1.7].forEach((d, i) => { pluck(51 + d, [74, 78, 81, 85][i], .2, 0, .5); });
  for (let i = 0; i < 8; i++) tap(51.5 + i * .118, .28); slip(51 + SLIP);
  rise(52.6, 1.38, .22); roll(53, .98, .22);
  // 54 to 60: the languages. Each one leaves the folder with some air and lands with a note, a step higher than the last.
  crash(54, .24); boom(54, .6); groove(54, 58, { claps: 0, run: .35, open: 1300, ahead: 1 }); NAMES.forEach((_, i) => { const from = 54 + START + i * LEAVE; whoosh(from, .07, false); pluck(from + FLIGHT, [62, 64, 66, 69, 71, 74, 76, 78, 81, 83, 86, 88, 90, 93][i], .22, i % 2 ? .35 : -.35, .5, .7); pop(from + FLIGHT, i, .2); });
  groove(58, 60, { hats: 1.1, ahead: 1 }); tune(54, .12, TUNE.filter(n => n[1] >= 3), 60); clap(57.5, .3); rise(58.6, 1.38, .22); roll(59, .98, .22);
  // The end.
  crash(60, .3); boom(60, .8); groove(60, 64, { hats: 1.2, ahead: -3 }); [[78, 0], [81, .75], [78, 1.25], [76, 1.5], [78, 2], [81, 2.5], [83, 3], [85, 3.5]].forEach(([n, d]) => { pluck(60 + d, n, .15, .05, .5, 1.1); bell(60 + d, n + 12, .04); }); pop(61.4, 2); ORDER.forEach((_, i) => pop(61.9 + i * .06, i, .14));
  // The last chord rings out.
  kick(64); crash(64, .26); boom(64, .7); [50, 57, 62, 66, 69, 74].forEach((n, i) => { pluck(64 + i * .03, n, .2, i / 4 - .6, 3.2); bell(64 + i * .03, n + 12, .07, .6 - i / 4); }); end(64);
  return x.startRendering();
}
async function score() {
  const long = 4, tail = 5, sum = [new Float32Array(RATE * (LENGTH + tail)), new Float32Array(RATE * (LENGTH + tail))], wait = Array.from({ length: Math.ceil(LENGTH / long) }, (_, i) => i * long);
  await Promise.all(Array.from({ length: 4 }, async () => { while (wait.length) { const from = wait.shift(), b = await piece(from, long, tail); for (let k = 0; k < 2; k++) { const d = b.getChannelData(k), o = sum[k], p = from * RATE; for (let i = 0; i < d.length && p + i < o.length; i++) o[p + i] += d[i]; } } }));
  // The loud moments are held back a little, so that the rest can be louder.
  const x = new OfflineAudioContext(2, RATE * LENGTH, RATE), s = x.createBufferSource(), b = x.createBuffer(2, sum[0].length, RATE), more = x.createGain(), last = x.createDynamicsCompressor(), soft = x.createWaveShaper(); sum.forEach((d, k) => b.copyToChannel(d, k)); s.buffer = b; more.gain.value = 1.5; last.threshold.value = -13; last.ratio.value = 4; last.attack.value = .003; last.release.value = .14; soft.oversample = '4x'; soft.curve = Float32Array.from({ length: 2049 }, (_, i) => Math.tanh((i / 1024 - 1) * 1.3)); s.connect(more); more.connect(last); last.connect(soft); soft.connect(x.destination); s.start();

  const made = await x.startRendering(); let top = 0; for (let k = 0; k < 2; k++) for (const v of made.getChannelData(k)) top = Math.max(top, Math.abs(v)); for (let k = 0; k < 2; k++) { const d = made.getChannelData(k), fade = RATE * .4; for (let i = 0; i < d.length; i++) d[i] *= .89 / top; for (let i = 0; i < fade; i++) d[d.length - 1 - i] *= i / fade; } return made;

}
// How loud each of the 48 bars on the music page is at a moment, from the lowest to the highest notes.
function listen(made) {
  const d = made.getChannelData(0), N = 2048, kept = new Map(); const at = f => { const start = Math.max(0, Math.round(f / FPS * RATE) - N / 2), re = new Float64Array(N), im = new Float64Array(N); for (let i = 0; i < N; i++) re[i] = (d[start + i] || 0) * (.5 - .5 * Math.cos(6.2832 * i / N));
    for (let i = 1, j = 0; i < N; i++) { let b = N >> 1; for (; j & b; b >>= 1) j ^= b; j ^= b; if (i < j) [re[i], re[j]] = [re[j], re[i]]; } for (let s = 2; s <= N; s <<= 1) { const w = -6.283185307 / s; for (let i = 0; i < N; i += s) for (let k = 0; k < s / 2; k++) { const a = i + k, b = a + s / 2, cr = Math.cos(w * k), ci = Math.sin(w * k), tr = re[b] * cr - im[b] * ci, ti = re[b] * ci + im[b] * cr; re[b] = re[a] - tr; im[b] = im[a] - ti; re[a] += tr; im[a] += ti; } }
    return Array.from({ length: 48 }, (_, i) => { const a = Math.max(1, Math.floor(1.6 * 1.125 ** i)), b = Math.max(a + 1, Math.floor(1.6 * 1.125 ** (i + 1))); let m = 0; for (let k = a; k < b && k < N / 2; k++) m = Math.max(m, Math.hypot(re[k], im[k])); return clamp((20 * Math.log10(m / 40 + 1e-6) + 34 + i * .35) / 40); }); };
  const get = f => { if (!kept.has(f)) kept.set(f, at(f)); return kept.get(f); };
  return (i, t) => { const f = Math.round(t * FPS); let v = 0; for (let k = 0; k < 9; k++) v = Math.max(v, get(f - k)[i] - k * .055); return Math.max(0, v); };
}
