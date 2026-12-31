// The introduction film of Power Explorer: 66 seconds, drawn by code. Every picture depends on the time alone, so any moment can be drawn by itself.
const W = 1920, H = 1080, FPS = 60, LENGTH = 66, BAR = 104;
const INK = '#1d1145', YELLOW = '#ffc53d', IMG = '../../website/img/', ICONS = '../../website/icons/';

// --- Time and movement ---
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const seg = (t, from, long) => clamp((t - from) / long);
const mix = (a, b, k) => a + (b - a) * k;
const out = k => 1 - (1 - k) ** 4;
const inout = k => k < .5 ? 4 * k ** 3 : 1 - (2 - 2 * k) ** 3 / 2;
const back = k => 1 + 2.5 * (k - 1) ** 3 + 1.5 * (k - 1) ** 2;
const spring = k => k <= 0 ? 0 : k >= 1 ? 1 : 1 - Math.exp(-6.5 * k) * Math.cos(11 * k);

// --- The order of the film. The music reads these times, too. ---
const T = { open: 0, logo: 6, files: 10, video: 16, music: 22, island: 26, search: 30, downloads: 34, archives: 38, viewer: 41, walls: 44, big: 46, copies: 47.5, check: 49, facts: 51, langs: 54, end: 60 };
const TABS = [
  { id: 'home', name: 'Power Explorer', icon: 'logo', col: YELLOW, on: INK, at: 9.8 },
  { id: 'files', name: 'Files', icon: 'app-files', col: '#1d5fd6', on: '#fff' },
  { id: 'video', name: 'Video player', icon: 'app-video', col: '#35228a', on: '#fff' },
  { id: 'music', name: 'Music player', icon: 'app-music', col: '#7d2358', on: '#fff' },
  { id: 'island', name: 'Island', icon: 'app-island', col: '#0b0b10', on: '#fff' },
  { id: 'search', name: 'Search', icon: 'app-search', col: '#0d1838', on: '#fff' },
  { id: 'downloads', name: 'Download manager', icon: 'app-downloads', col: '#0b6b40', on: '#fff' },
  { id: 'archives', name: 'Archives', icon: 'app-archives', col: '#c2410c', on: '#fff' },
  { id: 'viewer', name: 'Viewer', icon: 'app-viewer', col: '#0b6e6a', on: '#fff' },
  { id: 'walls', name: 'Wallpapers', icon: 'app-wallpaper', col: '#1466b3', on: '#fff' },
  { id: 'big', name: 'Free up space', icon: 'app-space', col: '#ffb27a', on: INK },
  { id: 'check', name: 'PC check', icon: 'app-check', col: '#6ad2ff', on: INK }].map(tab => ({ at: T[tab.id], ...tab }));
// The languages as they call themselves, in the order in which they come out of the folder, and the place of each: row and seat.
const NAMES = [['English', 0], ['فارسی', 1], ['Español', 2], ['Français', 0], ['Deutsch', 1], ['Italiano', 2], ['Português', 0], ['Türkçe', 1], ['Русский', 2], ['العربية', 0], ['简体中文', 1], ['日本語', 2], ['한국어', 0], ['हिन्दी', 1]];

// --- Pictures ---
const PICTURES = ['app-files', 'files-pictures', 'quick-look', 'player-ui', 'room-film', 'cover-evening-by-the-sea', 'cover-winter-radio', 'island-several', 'island-song', 'island-finished', 'island-timer', 'island-battery',
  'search-file', 'search-sum', 'view-photo', 'view-pdf', 'view-sheet', 'view-letter', 'app-viewer', 'view-list', 'big-found', 'copies-found', 'app-check',
  'photo-aurora-bay-960', 'photo-autumn-ridge-960', 'photo-harbour-dawn-960', 'photo-north-shore-960', 'photo-red-cabins-960'];
const pic = {}, icon = {};
// A picture without its see-through edge.
function trimmed(i, w, h) { const all = sheet(w, h, x => x.drawImage(i, 0, 0)), d = all.getContext('2d').getImageData(0, 0, w, h).data; let l = w, r = 0, o = h, u = 0; for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (d[(y * w + x) * 4 + 3] > 235) { l = Math.min(l, x); r = Math.max(r, x + 1); o = Math.min(o, y); u = Math.max(u, y + 1); } return sheet(r - l, u - o, x => x.drawImage(i, -l, -o)); }
const sheet = (w, h, draw) => { const c = Object.assign(document.createElement('canvas'), { width: w, height: h }), x = c.getContext('2d'); x.imageSmoothingQuality = 'high'; draw(x); return c; };
async function load() {
  const get = async url => { const i = new Image(); i.src = url; await i.decode(); return i; };
  await Promise.all([
    ...PICTURES.map(async n => { const i = await get(IMG + n + '.webp'), w = i.naturalWidth, h = i.naturalHeight; pic[n] = n.startsWith('island') ? trimmed(i, w, h) : n === 'player-ui' ? i : sheet(w, h, x => { x.beginPath(); x.roundRect(0, 0, w, h, w / 80); x.clip(); x.drawImage(i, 0, 0); }); }),
    ...TABS.map(async tab => { const i = await get(ICONS + tab.icon + '.svg'); icon[tab.icon] = sheet(512, 512, x => x.drawImage(i, 0, 0, 512, 512)); }),
    ...[400, 500, 600, 700, 800].map(w => document.fonts.load(`${w} 40px Rubik`, 'Power')), document.fonts.load('800 40px Vazirmatn', 'فارسی'), ...NAMES.map(([n]) => document.fonts.load('700 40px Rubik', n)), document.fonts.load('800 40px Rubik', 'فارسی')]);
}

// --- Small tools for drawing ---
let c;
const at = (x, y, draw, { s = 1, sx = s, sy = s, r = 0, a = 1 } = {}) => { if (a <= 0 || !sx || !sy) return; c.save(); c.globalAlpha *= a; c.translate(x, y); if (r) c.rotate(r); if (sx !== 1 || sy !== 1) c.scale(sx, sy); draw(); c.restore(); };
const box = (x, y, w, h, r, fill) => { c.beginPath(); c.roundRect(x, y, w, h, r); if (fill) { c.fillStyle = fill; c.fill(); } };
const down = (y0, y1, ...cols) => { const g = c.createLinearGradient(0, y0, 0, y1); cols.forEach((k, i) => g.addColorStop(i / (cols.length - 1), k)); return g; };
const font = (weight, size, tight = -.03) => { c.font = `${weight} ${size}px Rubik, Vazirmatn, "Segoe UI", sans-serif`; c.letterSpacing = size * tight + 'px'; };
const wide = (text, weight, size, tight) => { font(weight, size, tight); return c.measureText(text).width; };
const glow = (x, y, r, col, a) => { const g = c.createRadialGradient(x, y, 0, x, y, r); g.addColorStop(0, col); g.addColorStop(1, col.slice(0, 7) + '00'); c.save(); c.globalAlpha *= a; c.fillStyle = g; c.fillRect(x - r, y - r, 2 * r, 2 * r); c.restore(); };
const shadows = {};
// The shadow under a window, drawn once for each size.
function shadow(x, y, w, h, r, a = .45) {
  const key = Math.round(w / h * 50), s = shadows[key] ??= sheet(480, Math.round(480 * (h + 360) / (w + 360)), q => { const f = 480 / (w + 360); q.filter = `blur(${46 * f}px)`; q.fillStyle = '#0a0424'; q.beginPath(); q.roundRect(180 * f, 180 * f, w * f, h * f, r * f); q.fill(); });
  const p = 180 * w / 1160; c.save(); c.globalAlpha *= a; c.drawImage(s, x - p, y - p + w * .032, w + 2 * p, h + 2 * p); c.restore();
}
const win = (name, x, y, w, o = {}) => { const p = pic[name], h = w * p.height / p.width; at(x + w / 2, y + h / 2, () => { if (o.shadow !== 0) shadow(-w / 2, -h / 2, w, h, w / 80, o.shadow); c.drawImage(p, -w / 2, -h / 2, w, h); }, o); };

// Lines of text that rise out of nothing, one after the other, and sink away again.
function lines(t, list, x, y, size, { weight = 800, col = '#fff', align = 'left', lead = 1.02, tight = -.035, gap = .09, end = 1e9 } = {}) {
  list.forEach((text, i) => {
    const k = out(seg(t, i * gap, .55)), gone = inout(seg(t, end + i * .05, .3)); if (k <= 0 || gone >= 1) return;
    font(weight, size, tight); const w = c.measureText(text).width, left = align === 'center' ? x - w / 2 : x, base = y + i * size * lead;
    c.save(); c.beginPath(); c.rect(left - size * .1, base - size * .86, w + size * .3, size * 1.12); c.clip(); c.fillStyle = col; c.fillText(text, left, base + (1 - k) * size * 1.12 - gone * size * 1.12); c.restore();
  });
}
const quiet = (t, list, x, y, size, o = {}) => list.forEach((text, i) => { const k = out(seg(t, .3 + i * .07, .5)) * (1 - seg(t, (o.end ?? 1e9), .25)); if (k <= 0) return; c.save(); c.globalAlpha *= k; font(o.weight || 400, size, -.01); c.fillStyle = o.col || '#fff'; const w = o.align === 'center' ? c.measureText(text).width / 2 : 0; c.fillText(text, x - w, y + i * size * 1.38 + (1 - k) * 16); c.restore(); });
function key(x, y, text, pressed, size = 40) { const w = Math.max(size * 1.9, wide(text, 600, size, 0) + size * 1.3), h = size * 1.85, d = 9 * (1 - pressed); box(x, y + 9, w, h, 14, '#b9b0d6'); box(x, y + 9 - d, w, h, 14, '#fff'); font(600, size, 0); c.fillStyle = INK; c.fillText(text, x + (w - c.measureText(text).width) / 2, y + 9 - d + h * .66); return w; }

// --- The logo: a folder on two engines ---
const LOGO = { back: new Path2D('M9 13 a6 6 0 0 1 6 -6 H24 a5 5 0 0 1 3.6 1.5 L30.5 11.5 H49 a6 6 0 0 1 6 6 V34 H9Z'), fire: new Path2D('M14 43 H27 C28 51 24 54 20.5 61.5 C17 54 13 51 14 43Z'), core: new Path2D('M17 43 H24 C24.5 48 22.5 50 20.5 54 C18.5 50 16.5 48 17 43Z') };
// x, y: the middle of the folder. s: pixels for each of its 64 units. Between back and front there is room for what goes in.
function logo(x, y, s, t, { engines = 1, fire = 1, inside, after, r = 0, squash = 0 } = {}) {
  at(x, y, () => {
    c.translate(-32, -26);
    [0, 23].forEach((dx, i) => { if (fire > 0) { const f = fire * (1 + .13 * Math.sin(t * 41 + i * 2) + .09 * Math.sin(t * 67 + i)); c.save(); c.translate(dx + 20.5, 43); c.scale(.96 + .06 * Math.sin(t * 53 + i * 3), f); c.translate(-20.5, -43); c.fillStyle = down(43, 61, '#FF8A2E', '#FF4B4B'); c.fill(LOGO.fire); c.fillStyle = '#FFF0A8'; c.fill(LOGO.core); c.restore(); } });
    const e = (1 - engines) * -9; [13, 36].forEach(ex => box(ex, 38 + e, 15, 7.5, 2.5, down(38 + e, 45.5 + e, '#7C66FF', '#3A1FC0')));
    c.fillStyle = down(7, 34, '#F79A20', '#D96F0C'); c.fill(LOGO.back);
    if (inside) inside();
    box(6.5, 16.5, 51, 24.5, 6.5, down(16.5, 41, '#FFE07A', '#FFAA26'));
    if (after) after();
  }, { sx: s * (1 + squash * .1), sy: s * (1 - squash * .12), r });
}

// --- The crab of Rust: it walks along the folder, slips, and hangs by one claw ---
const CRAB = { claw1: new Path2D('M-1 3C-15 -1 -20 -20 -7 -35C-8 -24 -4 -17 2 -13L3 3Z'), claw2: new Path2D('M1 3C15 -2 19 -18 8 -31C8 -23 4 -17 -2 -13L-3 3Z'), arm: new Path2D('M34 -4Q50 -4 53 -20'), leg1: new Path2D('M26 8L45 13Q48 15 47 18L41 40L38 21L22 17Z'), leg2: new Path2D('M30 0L57 5Q61 7 60 11L51 38L50 17L32 14Z'), belly: new Path2D('M-41 4Q0 34 41 4Z'),
  shell: new Path2D('M-43 4L-50 -0.3 L-42.1 -3.3L-47.8 -8.7 L-39.3 -10.2L-43.6 -16.5 L-34.8 -16.6L-37.4 -23.4 L-28.8 -22L-29.6 -29.1 L-21.5 -26.3L-20.5 -33.4 L-13.3 -29.3L-10.5 -36.1 L-4.5 -30.8L0 -36.9 L4.5 -30.8L10.5 -36.1 L13.3 -29.3L20.5 -33.4 L21.5 -26.3L29.6 -29.1 L28.8 -22L37.4 -23.4 L34.8 -16.6L43.6 -16.5 L39.3 -10.2L47.8 -8.7 L42.1 -3.3L50 -0.3 L43 4Q26 17 0 17Q-26 17 -43 4Z'), mouth: new Path2D('M-5.5 8.5H5.5C5 13.5 -5 13.5 -5.5 8.5Z') };
function crab(t, step, bothArms) {
  const red = down(-37, 40, '#ff7a1c', '#f03c00'), dark = '#a52b00';
  const leg = (path, side, col, phase) => { c.save(); c.scale(side, 1); c.translate(28, 6); c.rotate(Math.sin(t * (step ? 18 : 7) + phase) * (step ? .22 : .1)); c.translate(-28, -6); c.fillStyle = col; c.fill(path); c.restore(); };
  const arm = side => { c.save(); c.scale(side, 1); c.translate(34, -4); c.rotate(Math.sin(t * 6 + side) * .12); c.translate(-34, 4); c.strokeStyle = '#f55008'; c.lineWidth = 9; c.lineCap = 'round'; c.stroke(CRAB.arm); c.translate(53.5, -20); c.rotate(.24); c.fillStyle = red; const s = Math.abs(Math.sin(t * 7)) * .16; c.save(); c.rotate(-s); c.fill(CRAB.claw1); c.restore(); c.rotate(s); c.fill(CRAB.claw2); c.restore(); };
  leg(CRAB.leg1, -1, dark, 0); leg(CRAB.leg1, 1, dark, 2); if (bothArms) arm(-1); arm(1);
  c.fillStyle = dark; c.fill(CRAB.belly); leg(CRAB.leg2, -1, red, 3); leg(CRAB.leg2, 1, red, 1);
  c.fillStyle = red; c.strokeStyle = red; c.lineWidth = 2; c.lineJoin = 'round'; c.fill(CRAB.shell); c.stroke(CRAB.shell);
  const blink = (t % 2.3) < .1 ? .15 : 1; c.save(); c.translate(0, -3); c.scale(1, blink); for (const x of [-10, 10]) { c.fillStyle = '#1d0a05'; c.beginPath(); c.ellipse(x, 0, 6.4, 8, 0, 0, 7); c.fill(); c.fillStyle = '#fff'; c.beginPath(); c.ellipse(x - 2.2, -3.5, 2.5, 3.5, 0, 0, 7); c.fill(); } c.restore();
  c.fillStyle = '#1d0a05'; c.fill(CRAB.mouth);
}
const SLIP = 1.45;
function crabOnLogo(t) {
  const hang = t > SLIP + .38, fall = seg(t, SLIP, .38), claw = (path) => at(61.5, 34, () => { c.fillStyle = down(-35, 5, '#ff7a1c', '#f03c00'); c.fill(path); }, { s: .4, r: -1.36 });
  const swing = hang ? .42 * Math.exp(-(t - SLIP - .38) * .7) * Math.sin((t - SLIP - .38) * 5.2) + .05 * Math.sin(t * 2.4) : 0;
  const turned = draw => { c.save(); c.translate(58, 33); c.rotate(swing); c.translate(-58, -33); draw(); c.restore(); };
  if (hang) return { inside: () => turned(() => claw(CRAB.claw2)), after: () => turned(() => { c.strokeStyle = '#f55008'; c.lineWidth = 3.2; c.lineCap = 'round'; c.stroke(new Path2D('M61.5 34Q69.5 37 67 50.5')); at(76.9, 56.8, () => crab(t, false, false), { s: .34, r: .384 - swing * .8 }); claw(CRAB.claw1); }) };
  if (t < .5) return { inside: () => at(27, mix(34, 3.4, back(seg(t, .1, .38))), () => crab(t, false, true), { s: .34 }) };
  const x = mix(27, 57, seg(t, .5, SLIP - .5)), y = 3.4 - Math.abs(Math.sin(t * 18)) * .7;
  return { after: () => at(mix(x, 76.9, fall), mix(y, 56.8, fall * fall) - Math.sin(fall * Math.PI) * 5, () => crab(t, true, true), { s: .34, r: mix(fall ? .1 : Math.sin(t * 18) * .05, .384, fall) + Math.sin(fall * Math.PI) * .5 }) };
}

// --- 1. Many programs, and then one ---
const RING = [[1690, 160], [230, 180], [150, 640], [1770, 640], [600, 130], [1330, 130], [160, 410], [1760, 400], [250, 890], [610, 960], [1310, 960], [1680, 890]];
const ORDER = ['app-video', 'app-music', 'app-downloads', 'app-archives', 'app-files', 'app-viewer', 'app-search', 'app-island', 'app-wallpaper', 'app-space', 'app-check'];
const popAt = i => i < 4 ? i : 4 + (i - 4) * .125;
const flyAt = i => 5.35 + i * .055;
function opening(t) {
  c.fillStyle = '#fff'; c.fillRect(0, BAR * 0, W, H); glow(960, 560, 900, '#ffe9ad', .55);
  [['A program for films.'], ['One for music.'], ['One for downloads.'], ['One for archives.'], ['And more for all the rest.']].forEach((l, i) => { if (t >= i - .01 && t < i + 1.3) lines(t - i + (i ? .06 : .6), l, 960, i < 4 ? 690 : 600, i < 4 ? 108 : 106, { col: INK, align: 'center', end: i === 0 ? 1.4 : i < 4 ? .86 : .94 }); });
}
const orOne = t => { if (t >= 5 && t < 6.2) lines(t - 5, ['Or just one.'], 960, 330, 150, { col: INK, align: 'center', end: .84 }); };
function icons(t) {
  ORDER.forEach((name, i) => {
    const p = popAt(i), k = spring(seg(t, i ? p - .05 : -.3, .7)); if (k <= 0) return;
    const go = i < 4 ? inout(seg(t, p + .72, .45)) : 1, [rx, ry] = RING[i], bob = Math.sin(t * 1.9 + i * 1.7) * 10 * go;
    let x = mix(960, rx, go), y = mix(420, ry, go) + bob, s = mix(280, 158, go), r = Math.sin(t * 1.3 + i) * .06 * go;
    const f = seg(t, flyAt(i), .5), g = f * f * (3 - 2 * f); if (f >= 1) return;
    x = mix(x, 960, g); y = mix(y, 545, g) - Math.sin(g * Math.PI) * 190; s = mix(s, 88, g); r += g * (i % 2 ? 2.4 : -2.4);
    at(x, y, () => { c.save(); c.globalAlpha = .2 * (1 - g); shadows.icon ??= sheet(280, 280, q => { q.filter = 'blur(12px)'; q.fillStyle = INK; q.beginPath(); q.roundRect(56, 56, 168, 168, 48); q.fill(); }); c.drawImage(shadows.icon, -.7 * s, -.64 * s, 1.4 * s, 1.4 * s); c.restore();
 c.drawImage(icon[name], -s / 2, -s / 2, s, s); }, { s: k, r });
  });
}

// --- 2. The folder gets its engines ---
const LOGO_AT = t => { const rise = inout(seg(t, 7.78, .5)), hover = Math.sin(t * 2.1) * 7 * rise; return [960, mix(600, 322, rise) + hover, mix(7.4, 6.4, rise)]; };
function yellow(t) { c.fillStyle = YELLOW; c.fillRect(0, 0, W, H); glow(960, 420, 1000, '#ffe28a', .75); }
function folder(t) {
  if (t < 5.05) return;
  const came = back(seg(t, 5.05, .45)), [x, y0, s] = LOGO_AT(t), y = y0 + (1 - came) * 760;
  let gulp = 0; ORDER.forEach((_, i) => { const d = t - flyAt(i) - .47; if (d > 0 && d < .22) gulp = Math.max(gulp, Math.sin(d / .22 * Math.PI)); });
  const eng = back(seg(t, 6.95, .28)), fire = t < 7.45 ? 0 : t < 7.85 ? .55 + .35 * Math.sin(t * 70) : mix(1.55, 1, seg(t, 7.9, 1)), shake = t > 7.4 && t < 7.95 ? Math.sin(t * 95) * 5 : 0;
  if (t > 7.4) glow(x, y + 28 * s, 420, '#ff8a2e', .5 * seg(t, 7.4, .3) * (1 - seg(t, 8.3, 1) * .6));
  const home = inout(seg(t, 9.72, .5)); if (home >= 1) return;
  logo(mix(x, 66, home) + shake, mix(y, 64, home), mix(s, .84, home), t, { engines: eng, fire, squash: gulp - .6 * seg(t, 6.95, .1) * (1 - seg(t, 7.05, .3)), inside: () => { if (t < 6.4) { c.save(); c.setTransform(1, 0, 0, 1, 0, 0); icons(t); c.restore(); } } });
  smoke(t);
}
function smoke(t) { if (t < 7.45 || t > 9.3) return; for (let i = 0; i < 26; i++) { const b = 7.45 + i * .022, k = seg(t, b, 1.15); if (k <= 0 || k >= 1) continue; const side = i % 2 ? 1 : -1, a = (i * 137.5 % 60 - 30) / 57; c.save(); c.globalAlpha = .8 * (1 - k) ** 1.4; c.fillStyle = i % 3 ? '#fff6dc' : '#ffe6a6'; c.beginPath(); c.arc(960 + side * (75 + out(k) * (230 + i * 13)), 890 - 60 * k + a * 60 + out(k) * a * 80, 26 + 74 * out(k), 0, 7); c.fill(); c.restore(); } }
function name(t) {
  const end = 9.62; lines(t - 8.03, ['Power Explorer'], 960, 764, 190, { col: INK, align: 'center', tight: -.045, end: end - 8 });
  quiet(t - 8.35, ['All of them in one file explorer'], 960, 854, 56, { col: '#4b3a12', align: 'center', weight: 500, end: end - 8.35 });
}

// --- The pages of the apps. t counts from the moment the tab opens. ---
const page = (a, b) => { c.fillStyle = down(BAR, H, a, b); c.fillRect(0, 0, W, H); };
const words = (t, head, sub, o = {}) => { const size = o.size || 96, y = o.y || 540 - (head.length - 1) * size * .5; lines(t - (o.at || .22), head, o.x || 104, y, size, { col: o.col, end: o.end ? o.end - (o.at || .22) : undefined }); if (sub) quiet(t - (o.at || .22), sub, o.x || 104, y + (head.length - 1) * size * 1.02 + 74, 38, { col: o.dim, end: o.end ? o.end - (o.at || .22) : undefined }); };
const rise = (t, from = .25) => out(seg(t, from, .75));

function files(t) {
  page('#1d5fd6', '#123f9c'); glow(1300, 620, 900, '#5b9bff', .5);
  words(t, ['Your folders,', 'now with tabs'], ['Copy, drag, rename and undo,', 'as you are used to'], { dim: '#e3edff', end: 3.75, size: 84 });
  words(t, ['Look inside', 'with Space'], ['Without opening anything'], { dim: '#e3edff', at: 4, size: 84 });
  if (t > 3.9) { const k = back(seg(t, 3.95, .35)); at(104, 745, () => key(0, 0, 'Space', t > 4.12 && t < 4.35 ? 1 : 0, 44), { a: clamp(k), s: .8 + .2 * k }); }
  const k = rise(t), x = 780, w = 1050, y = mix(H + 60, 262, k), z = 1 + .012 * t;
  const swap = seg(t, 2, .22), look = seg(t, 4.2, .2), tilt = { s: z, r: (1 - k) * .05 };
  win('app-files', x, y, w, tilt); if (swap) win('files-pictures', x, y, w, { ...tilt, a: swap, shadow: 0 }); if (look) win('quick-look', x, y, w, { ...tilt, a: look, shadow: 0 });
  if (t > .9 && t < 4.2) { const m = inout(seg(t, 1.1, .75)), px = mix(1700, 1830, m), py = mix(1030, 903, m), go = inout(seg(t, 2.5, .9)); pointer(mix(px, 1316, go), mix(py, 455, go), Math.max(1 - Math.abs(t - 1.98) / .12, 1 - Math.abs(t - 3.55) / .12, 0), seg(t, .9, .2) * (1 - seg(t, 4.05, .15))); }
}
function pointer(x, y, press, a) { at(x, y, () => { if (press > 0) { c.strokeStyle = 'rgba(255,197,61,.9)'; c.lineWidth = 6 * press; c.beginPath(); c.arc(0, 0, 46 - 26 * press, 0, 7); c.stroke(); } c.scale(1 - .12 * press, 1 - .12 * press); c.shadowColor = 'rgba(10,4,36,.45)'; c.shadowBlur = 14; c.shadowOffsetY = 5; c.fillStyle = '#fff'; c.strokeStyle = INK; c.lineWidth = 3.4; c.lineJoin = 'round'; const p = new Path2D('M0 0 L0 40 L9.500 31 L16 46 L23 43 L16.500 28.500 L29 28.500 Z'); c.fill(p); c.shadowColor = 'transparent'; c.stroke(p); }, { a, s: 1.15 }); }

function video(t) {
  page('#35228a', '#170c45'); const k = rise(t), w = 1180, h = 737.5, x = 676, y = mix(H + 60, 226, k), f = w / 1920;
  glow(1230, 600, 1000, t < 3 ? '#ff8d62' : '#ff8d62', .42 * k);
  words(t, ['Plays nearly', 'everything'], ['And knows where', 'you stopped'], { dim: '#d9d3f0', end: 2.75, size: 78 });
  words(t, ['Together', 'with friends'], ['Up to eight people,', 'in step'], { dim: '#d9d3f0', at: 3, size: 78 });
  at(x + w / 2, y + h / 2, () => {
    shadow(-w / 2, -h / 2, w, h, 15, .6); c.save(); box(-w / 2, -h / 2, w, h, 15, '#000'); c.clip(); c.translate(-w / 2, -h / 2);
    c.save(); c.translate(0, 92 * f); c.beginPath(); c.rect(0, 0, w, 1080 * f); c.clip(); scene(c, w, 1080 * f, { ...PHOTOS[0][1], t: 3 + t * 1.6 }); c.restore();
    c.drawImage(pic['player-ui'], 0, 0, w, h);
    [[1270, 307, 1290], [1588, 309, 1684]].forEach(([sx, sw, mid], i) => { const p = spring(seg(t, 3.1 + i * .25, .75)); if (p > 0) at(mid * f, 862 * f, () => { c.save(); box(-sw * f * .62, -174 * f * .62, sw * f * 1.24, 174 * f * 1.24, 9); c.clip(); c.drawImage(pic['room-film'], sx + 2, 804, sw - 4, 171, -sw * f * .62, -174 * f * .62, sw * f * 1.24, 174 * f * 1.24); c.restore(); }, { s: p }); });
    c.restore();
  }, { s: 1 + .008 * t, r: (1 - k) * .05 });
}

let bands = () => 0; // How loud the music is, for each bar and moment. Set when the music is ready.
function music(t) {
  const second = t >= 2, u = second ? t - 2 : t, flood = out(seg(t, 2, .6)); page('#7d2358', '#3d0f35'); if (second) { c.save(); c.beginPath(); c.arc(1300, 590, 2100 * flood, 0, 7); c.clip(); page('#0d3355', '#071c33'); c.restore(); }
  glow(1300, 560, 760, second ? '#58b8a6' : '#ff9a63', .42);
  for (let i = 0; i < 48; i++) { const v = bands(i, T.music + t) * rise(t, .1), h = 14 + 250 * v; box(20 + i * 39.4, H - h, 28, h + 20, 10, second ? 'rgba(130,226,206,.38)' : 'rgba(255,170,120,.38)'); }
  words(t, ['Every song', 'you have'], ['MP3, FLAC and nearly', 'everything else'], { dim: '#fbe0ea', y: 420 });
  const k = rise(t, .15), sleeve = 500, x = 880, y = 320, slide = second ? back(seg(t, 2.1, .5)) : back(seg(t, .55, .6)), hop = second ? 1 - Math.sin(seg(t, 1.94, .26) * Math.PI) * .06 : 1;
  at(x + sleeve / 2 + 70, y + sleeve / 2 + (1 - k) * 800, () => {
    at(sleeve * .5 * slide, 0, () => record(t, second ? 'cover-winter-radio' : 'cover-evening-by-the-sea', 470));
    shadow(-sleeve / 2, -sleeve / 2, sleeve, sleeve, 14, .55); c.save(); box(-sleeve / 2, -sleeve / 2, sleeve, sleeve, 14); c.clip(); c.drawImage(pic[second ? 'cover-winter-radio' : 'cover-evening-by-the-sea'], -sleeve / 2, -sleeve / 2, sleeve, sleeve); c.restore();
  }, { s: hop, r: -.03 + (1 - k) * .3 });
}
function record(t, cover, d) { const R = d / 2; c.save(); c.shadowColor = 'rgba(5,0,20,.5)'; c.shadowBlur = 40; c.shadowOffsetY = 16; c.fillStyle = '#121016'; c.beginPath(); c.arc(0, 0, R, 0, 7); c.fill(); c.restore(); c.save(); c.rotate(t * 3.5); c.lineWidth = 1.2; for (let i = 0; i < 17; i++) { c.strokeStyle = i % 4 ? 'rgba(255,255,255,.06)' : 'rgba(255,255,255,.13)'; c.beginPath(); c.arc(0, 0, R * (.42 + i * .034), 0, 7); c.stroke(); } const g = c.createConicGradient(0, 0, 0); [0, .12, .25, .5, .62, .75, 1].forEach((p, i) => g.addColorStop(p, `rgba(255,255,255,${i % 3 === 1 ? .16 : 0})`)); c.fillStyle = g; c.beginPath(); c.arc(0, 0, R * .98, 0, 7); c.fill(); c.beginPath(); c.arc(0, 0, R * .36, 0, 7); c.clip(); c.drawImage(pic[cover], -R * .36, -R * .36, R * .72, R * .72); c.restore(); c.fillStyle = '#f6f1ff'; c.beginPath(); c.arc(0, 0, 8, 0, 7); c.fill(); }

const ISLAND = [[.35, 'island-several'], [.95, 'island-song'], [1.95, 'island-finished'], [2.6, 'island-timer'], [3.3, 'island-battery']];
function island(t) {
  scene(c, W, H + 120, { ...PHOTOS[7][1], t: 8 + t * 1.5 }); c.fillStyle = down(560, H, 'rgba(6,16,38,0)', 'rgba(6,16,38,.62)'); c.fillRect(0, 560, W, H - 560); c.fillStyle = '#0b0b10'; c.fillRect(0, 0, W, BAR + 8);
  let i = ISLAND.findLastIndex(s => t >= s[0]); const size = n => { const p = pic[n]; return [p.width * 1.18, p.height * 1.18]; };
  if (i >= 0) {
    const [a, n] = ISLAND[i], k = spring(seg(t, a, .62)), [w1, h1] = size(n), [w0, h0] = i ? size(ISLAND[i - 1][1]) : [120, 40], w = mix(w0, w1, k), h = mix(h0, h1, k), show = seg(t, a + .1, .18), old = 1 - seg(t, a, .1), y = 150;
    c.save(); c.shadowColor = 'rgba(0,10,30,.45)'; c.shadowBlur = 50; c.shadowOffsetY = 18; const r = Math.min(h / 2, 62); box(960 - w / 2, y, w, h, r, '#000'); c.restore();
    c.save(); c.beginPath(); c.roundRect(960 - w / 2, y, w, h, r); c.clip(); if (i && old > 0) at(960, y + h0 / 2, () => c.drawImage(pic[ISLAND[i - 1][1]], -w0 / 2, -h0 / 2, w0, h0), { a: old }); at(960, y + h1 / 2, () => c.drawImage(pic[n], -w1 / 2, -h1 / 2, w1, h1), { a: show, s: mix(.92, 1, show) }); c.restore();
  }
  words(t, ['Always in sight'], ['Music, downloads, timer and battery at the top of your screen'], { y: 905, size: 104, dim: '#eef6ff' });
}

const typed = (t, text, from, speed) => text.slice(0, Math.floor(clamp((t - from) / speed, 0, text.length) + 1e-6));
function search(t) {
  scene(c, W, H + 60, { ...PHOTOS[2][1], t: 20 + t }); c.fillStyle = 'rgba(9,16,44,.5)'; c.fillRect(0, 0, W, H); c.fillStyle = '#0d1838'; c.fillRect(0, 0, W, BAR + 8);
  lines(t - .2, ['Any file, from a part of its name'], 960, 232, 84, { align: 'center', end: 2 }); lines(t - 2.35, ['And sums, too'], 960, 232, 84, { align: 'center' });
  const hold = t > .5 && t < .74 ? 1 : 0, ka = seg(t, .12, .2) * (1 - seg(t, .84, .18)); at(960, 560, () => { key(-215, 0, 'Alt', hold, 60); key(-40, 0, 'Space', hold, 60); }, { a: ka, s: .9 + .1 * ka });
  const k = back(seg(t, .75, .35)); if (k <= 0) return; const sum = t >= 2.42, p = pic[sum ? 'search-sum' : 'search-file'], w = 1080, f = w / 1080;
  const word = sum ? typed(t, '1250 * 12%', 2.44, .0625) : typed(t, 'holiday', .94, .0625).slice(0, t > 2.28 ? Math.max(0, 7 - Math.floor((t - 2.28) / .02)) : 9), ready = sum ? out(seg(t, 3.08, .3)) : out(seg(t, 1.2, .4)) * (1 - inout(seg(t, 2.22, .2))), h = mix(90, 732, ready) * f, x = 960 - w / 2, y = 296;
  at(960, y, () => { c.translate(-960, -y); shadow(x, y, w, Math.max(h, 200), 14, .55 * ready + .2); c.save(); box(x, y, w, h, 14, '#f3f3f3'); c.clip(); c.drawImage(p, x, y, w, 732 * f); c.fillStyle = '#f3f3f3'; c.fillRect(x + 74 * f, y + 4, 900, 80 * f); c.restore(); c.font = `400 ${30 * f}px "Segoe UI"`; c.letterSpacing = '0px'; c.fillStyle = '#1b1b1b'; c.fillText(word, x + 81 * f, y + 55 * f); if (t % .5 < .3 || word.length) { c.fillStyle = '#0a5fb8'; c.fillRect(x + 84 * f + c.measureText(word).width, y + 27 * f, 3, 36 * f); } }, { s: .92 + .08 * k, a: seg(t, .75, .12) });
}

const LOST = 2, AGAIN = 3;
function downloads(t) {
  page('#0b6b40', '#053d25'); glow(1330, 600, 900, '#35c77f', .35);
  words(t, ['Never starts', 'over'], ['After a lost connection, a download', 'goes on where it was'], { dim: '#d2f2df', size: 100 });
  const k = rise(t), part = t < LOST ? .62 * seg(t, .5, LOST - .5) ** .9 : t < AGAIN ? .62 : mix(.62, 1, seg(t, AGAIN, .68)), lost = t >= LOST && t < AGAIN, done = t > 3.7, cols = 17, rows = 9, g = 58, x = 860, y = 330 + (1 - k) * 800;
  box(x - 48, y - 128, cols * g + 88, rows * g + 226, 32, 'rgba(3,38,23,.55)');
  font(600, 36, -.01); c.fillStyle = '#fff'; c.fillText('Northern lights in 4K.mp4', x, y - 62); const pct = Math.round(part * 100) + '%'; font(800, 68, -.03); c.fillStyle = lost ? '#ffb1a0' : '#9ff0c4'; c.fillText(pct, x + cols * g - 8 - c.measureText(pct).width, y - 48);
  const n = cols * rows, lanes = 6; for (let i = 0; i < n; i++) { const lane = Math.floor(i / (n / lanes)), into = (i % (n / lanes)) / (n / lanes), p = clamp(part * (1 + .12 * Math.sin(lane * 2.1) * (1 - part))), on = into < p, now = !lost && !on && into < p + .07, px = x + i % cols * g, py = y + Math.floor(i / cols) * g, wave = done ? Math.sin(seg(t, 3.7 + (i % cols + Math.floor(i / cols)) * .012, .28) * Math.PI) : 0; at(px + 25, py + 25, () => box(-25, -25, 50, 50, 11, on ? wave > .01 ? '#fff' : '#5fe09b' : now ? `rgba(255,255,255,${.45 + .35 * Math.sin(t * 22 + i)})` : 'rgba(255,255,255,.1)'), { s: (on ? 1 : .86) + wave * .12 }); }
  const by = y + rows * g + 24; const note = lost ? 'No connection' : done ? 'Finished' : t >= AGAIN ? 'Going on from 62%' : 'Coming in 6 pieces at once'; const col = lost ? '#ff6b57' : done ? '#5fe09b' : '#ffc53d'; c.fillStyle = col; c.beginPath(); c.arc(x + 12, by + 19, 11, 0, 7); c.fill(); font(500, 34, -.01); c.fillStyle = '#fff'; c.fillText(note, x + 38, by + 31);
}

const FLY = [['photo-harbour-dawn-960', -385, -160, -.2], ['photo-red-cabins-960', -200, -305, -.09], ['photo-north-shore-960', 200, -305, .1], ['photo-autumn-ridge-960', 385, -160, .2], ['photo-aurora-bay-960', 0, -205, .02]];
function archives(t) {
  page('#c2410c', '#7a2405'); glow(1330, 640, 900, '#ff9a5a', .5); words(t, ['Opens RAR,', '7z and ZIP'], ['And nearly every other'], { dim: '#ffe9df', size: 100 });
  const k = rise(t, .15), x = 1300, y = 716 + (1 - k) * 700, w = 700, h = 440, z = inout(seg(t, .65, .75)), open = out(seg(t, 1.15, .5));
  at(x, y, () => {
    box(-w / 2, -h / 2 - 34 * open, w, h * .6, 40, '#8f2f06');
    FLY.forEach(([n, dx, dy, r], i) => { const f = back(seg(t, 1.2 + i * .07, .6)), p = pic[n], pw = 330, ph = pw * p.height / p.width; if (f > 0) at(dx * f, mix(60, dy - 40, f) + Math.sin(t * 2.4 + i) * 7, () => { shadow(-pw / 2, -ph / 2, pw, ph, 10, .5); box(-pw / 2 - 9, -ph / 2 - 9, pw + 18, ph + 18, 15, '#fff'); c.drawImage(p, -pw / 2, -ph / 2, pw, ph); }, { r: r * f, s: mix(.45, 1, clamp(f)) }); });
    const top = -h / 2 + 96, px = mix(-w / 2 + 46, w / 2 - 46, z); c.beginPath(); c.moveTo(-w / 2, h / 2 - 40); c.lineTo(-w / 2, top); const sag = 78 * z; c.bezierCurveTo(-w / 2 + (px + w / 2) * .35, top + sag, -w / 2 + (px + w / 2) * .65, top + sag, px, top); c.lineTo(w / 2, top); c.lineTo(w / 2, h / 2 - 40); c.arcTo(w / 2, h / 2, w / 2 - 40, h / 2, 40); c.lineTo(-w / 2 + 40, h / 2); c.arcTo(-w / 2, h / 2, -w / 2, h / 2 - 40, 40); c.fillStyle = down(top, h / 2, '#ffb26b', '#f5803a'); c.fill();
    if (z < 1) { c.beginPath(); c.roundRect(px, -h / 2 - 34 * open, w / 2 - px, 100, [0, 40, 0, 0]); c.fillStyle = '#ffb26b'; c.fill(); }
    for (let i = 0; i < 26; i++) { const tx = -w / 2 + 32 + i * 25.4; if (tx > px) { box(tx, top - 13, 13, 12, 3, '#ffe9d6'); box(tx + 12, top - 1, 13, 12, 3, '#ffe9d6'); } else { const q = (tx + w / 2) / (px + w / 2 + 1), dip = 3 * q * (1 - q) * sag; box(tx, top + dip - 5, 13, 12, 3, '#ffe9d6'); } }
    if (z < 1 || t < 2.9) { box(px - 20, top - 24, 40, 46, 10, '#fff'); at(px, top + 14, () => { box(-9, 0, 18, 74, 9, '#fff'); box(-4, 48, 8, 16, 4, '#c2410c'); }, { r: Math.sin(t * 9) * .12 + (z > 0 && z < 1 ? .5 : 0) }); }
    font(800, 92, -.03); c.fillStyle = '#7a2405'; const name = 'North trip.zip'; font(700, 58, -.02); c.fillText(name, -c.measureText(name).width / 2, h / 2 - 72);
  }, { r: z > 0 && z < 1 ? Math.sin(t * 40) * .004 : 0 });
}

const KINDS = [['view-photo', '.jpg'], ['view-pdf', '.pdf'], ['view-sheet', '.xlsx'], ['view-letter', '.docx'], ['app-viewer', '.ply'], ['view-list', '.md']];
function viewer(t) {
  page('#0b6e6a', '#053c42'); glow(1300, 600, 900, '#38c9bd', .4); words(t, ['Shows nearly', 'every file'], ['And changes none'], { dim: '#d3f1ec', size: 84 });
  KINDS.forEach(([n, e], i) => { const a = .25 + i * .44, k = back(seg(t, a, .42)); if (k <= 0) return; const later = KINDS.length - 1 - i, over = clamp((t - a - .44) / .44 + 0, 0, later), w = 1010; at(1300, 590, () => { win(n, -w / 2 + (1 - k) * 1300, -w * .3125 - over * 13, w, { r: (1 - k) * .28 + (i % 2 ? .018 : -.018) * Math.min(1, over), s: 1 - over * .022, shadow: .42 }); });
    const live = i === KINDS.length - 1 ? 1 : 1 - seg(t, a + .44, .1); at(820, 838, () => { font(800, 72, -.02); const tw = c.measureText(e).width; box(-34, -78, tw + 68, 112, 30, '#ffc53d'); c.fillStyle = INK; c.fillText(e, 0, 2); }, { a: live * seg(t, a + .06, .08), s: .8 + .2 * spring(seg(t, a + .05, .4)) }); });
}

const VIEWS = [{ ...PHOTOS[3][1], bx: .16 }, PHOTOS[4][1], PHOTOS[1][1], { ...PHOTOS[6][1], bx: .87, sx: .22 }];
function walls(t) {
  VIEWS.forEach((n, i) => { const k = i ? inout(seg(t, i * .5 - .1, .4)) : 1; if (k <= 0) return; c.save(); c.beginPath(); c.rect(W * (1 - k), 0, W, H); c.clip(); c.translate(W * .25 * (1 - k), 0); scene(c, W, H + 40, { ...n, t: 12 + t * 2 }); c.restore(); if (k < 1) { c.fillStyle = '#fff'; c.fillRect(W * (1 - k) - 5, 0, 10, H); } });
  c.fillStyle = 'rgba(12,20,54,.3)'; c.fillRect(0, 0, W, H); c.fillStyle = '#1466b3'; c.fillRect(0, 0, W, BAR + 8);
  lines(t - .15, ['A new view,', 'every day'], 960, 560, 168, { align: 'center', lead: 1 });
}
const tidy = (shot, a, b, light, head, col, w, size = 84) => t => { page(a, b); glow(1330, 620, 900, light, .6); words(t, head, null, { col, size, at: .12 }); const p = pic[shot], h = w * p.height / p.width, k = out(seg(t, .12, .6)); win(shot, 1290 - w / 2 + (1 - k) * 200, mix(H + 40, 592 - h / 2, k), w, { r: (1 - k) * .1, s: 1 + .012 * t }); };
const big = tidy('big-found', '#ffb27a', '#ff8f4d', '#ffe0c4', ['Finds what', 'fills your drive'], INK, 940), copies = tidy('copies-found', '#ffb27a', '#ff8f4d', '#ffe0c4', ['And the copies', 'you forgot'], INK, 940), check = tidy('app-check', '#6ad2ff', '#36abe6', '#d2f3ff', ['Checks your PC,', 'or one that you', 'want to buy'], INK, 1060, 74);

// --- What else is good to know, and the end ---
// They fly out of the folder, one on every quarter of a beat, and a figure counts them.
const PILL = { h: 92, size: 48, gap: 26, y: [704, 820, 936], font: () => { c.font = `700 ${PILL.size}px Rubik, "Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", "Malgun Gothic", "Nirmala UI", sans-serif`; c.letterSpacing = '0px'; } }, START = .5, LEAVE = .125, FLIGHT = .75;
let seats;
function seat(i) {
  seats ??= (() => { PILL.font(); const w = NAMES.map(([n]) => c.measureText(n).width + 84), all = []; for (const row of [0, 1, 2]) { const those = NAMES.map((n, j) => j).filter(j => NAMES[j][1] === row); let x = 960 - (those.reduce((s, j) => s + w[j], 0) + PILL.gap * (those.length - 1)) / 2; for (const j of those) { all[j] = { x: x + w[j] / 2, y: PILL.y[row], w: w[j] }; x += w[j] + PILL.gap; } } return all; })();
  return seats[i];
}
function language(i, l, inFolder) {
  const k = seg(l, START + i * LEAVE, FLIGHT); if (k <= 0 || k < .3 !== inFolder) return;
  const { x, y, w } = seat(i), tab = TABS[1 + i % (TABS.length - 1)], g = k * k * (3 - 2 * k), side = Math.sign(x - 940) || 1, land = l - START - i * LEAVE - FLIGHT, beat = l - 3.5 - i * .045, hop = beat > 0 && beat < 2 ? Math.sin(seg(beat % 1, 0, .34) * Math.PI) * 20 : 0, squash = land > 0 ? Math.exp(-9 * land) * Math.sin(land * 26) * .16 : 0, gone = inout(seg(l, 5.62 + i * .014, .3));
  at(mix(940, x, g) + side * Math.sin(k * Math.PI) * 60, mix(215, y, k * k) - Math.sin(k * Math.PI) * 250 + gone * 60 - hop, () => { box(-w / 2, -PILL.h / 2, w, PILL.h, 30, tab.col); PILL.font(); c.fillStyle = tab.on; c.textBaseline = 'middle'; c.fillText(NAMES[i][0], -w / 2 + 42, 4); }, { sx: mix(.35, 1, g) * (1 + squash) * (1 - gone), sy: mix(.35, 1, g) * (1 - squash) * (1 - gone), r: Math.sin(k * Math.PI) * .22 * side, a: 1 - gone });
}
function languages(l) {
  const said = ['Speaks ', String(clamp(Math.floor((l - START - FLIGHT) / LEAVE) + 1, 2, NAMES.length)), ' languages'], size = 128; font(800, size, -.04);
  const slot = c.measureText(String(NAMES.length)).width, parts = [c.measureText(said[0]).width, slot, c.measureText(said[2]).width]; let x = 960 - parts.reduce((a, b) => a + b) / 2;
  said.forEach((text, i) => { font(800, size, -.04); lines(l - .3 - i * .06, [text], x + (i === 1 ? (slot - c.measureText(text).width) / 2 : 0), 594, size, { col: INK, tight: -.04, end: 5.35 - i * .06 }); x += parts[i]; });
  NAMES.forEach((_, i) => language(i, l, false));
}
function facts(t) {
  yellow(t); const l = t - (T.langs - T.facts), e = t - (T.end - T.facts), m = inout(seg(l, -.1, .6)), x = mix(1310, 940, m), y = mix(500, 236, m) + Math.sin(t * 2.1) * 8, s = mix(7.1, 4.7, m);
  glow(x, y + 25 * s, 400, '#ff8a2e', .4);
  [['Written in Rust', .2], ['Free and open source', .7], ['Light and dark', 1.2], ['No account', 1.7]].forEach(([text, a], i) => lines(t - a, [text], 104, 412 + i * 122, 88, { col: INK, end: 2.85 - a + i * .04 }));
  const there = crabOnLogo(t);
  logo(x, y, s, t, { ...there, inside: () => { c.save(); c.setTransform(1, 0, 0, 1, 0, 0); NAMES.forEach((_, i) => language(i, l, true)); c.restore(); there.inside?.(); } });
  if (l > 0 && e < .1) languages(l);
  if (e < .1) return;
  lines(e - .15, ['Power Explorer'], 960, 668, 176, { col: INK, align: 'center', tight: -.045 });
  quiet(e - .55, ['A file explorer with apps in its tabs. Free, for Windows 10 and 11.'], 960, 744, 44, { col: '#4b3a12', align: 'center', weight: 500 });
  const p = spring(seg(e, 1.4, .7)), url = 'mhabedini.github.io/power-explorer'; at(960, 838, () => { const w = wide(url, 700, 46, -.01) + 92; box(-w / 2, -48, w, 96, 26, INK); font(700, 46, -.01); c.fillStyle = '#fff'; c.fillText(url, -w / 2 + 46, 16); }, { s: p });
  ORDER.forEach((n, i) => { const k = spring(seg(e, 1.9 + i * .06, .6)); at(960 + (i - (ORDER.length - 1) / 2) * 112, 982 + Math.sin(t * 2 + i * .6) * 4, () => c.drawImage(icon[n], -42, -42, 84, 84), { s: k }); });
}

// --- The bar with the tabs ---
const SCENES = [['files', files], ['video', video], ['music', music], ['island', island], ['search', search], ['downloads', downloads], ['archives', archives], ['viewer', viewer], ['walls', walls], ['big', big], ['copies', copies], ['check', check], ['facts', facts]];
function tabs(t) {
  const list = []; let x = 16; const gone = seg(t, T.langs - .1, .5);
  TABS.forEach((tab, i) => {
    if (t < tab.at - .1) return; const next = TABS[i + 1]?.at ?? T.facts, full = 104 + wide(tab.name, 700, 34, -.02) + 28, small = 92;
    let w = out(seg(t, tab.at - .1, .4)) * mix(full, small, inout(seg(t, next, .42))); if (i === 0) w = mix(w, full, inout(seg(t, T.facts, .42))); else w *= 1 - inout(seg(gone, (TABS.length - i) * .03, .5));
    const active = i === 0 ? t < TABS[1].at || t >= T.facts : t >= tab.at && t < next;
    list.push({ tab, x, w, active, open: i === 0 ? clamp((w - small) / (full - small)) : 1 - inout(seg(t, next, .3)) }); x += w - 2;
  });
  return list;
}
const colour = (tab, t) => tab.id === 'music' && t >= T.music + 2.15 && t < T.island + 2 ? '#0d3355' : tab.col;
function strip(t, list) {
  const inn = out(seg(t, 9.7, .4)), off = inout(seg(t, T.langs + .1, .5)), dy = -(BAR + 10) * (1 - inn + off); if (inn <= 0 || off >= 1) return;
  c.save(); c.translate(0, dy); c.fillStyle = '#fff'; c.fillRect(0, 0, W, BAR);
  for (const { tab, x, w, active, open } of [...list.filter(q => !q.active), ...list.filter(q => q.active)]) { if (w < 6) continue; const top = active ? 16 : 24, r = Math.min(30, w / 2), q = 26;
    c.fillStyle = colour(tab, t); c.beginPath(); c.moveTo(x, BAR + 1); c.lineTo(x, top + r); c.arcTo(x, top, x + r, top, r); c.lineTo(x + w - r, top); c.arcTo(x + w, top, x + w, top + r, r); c.lineTo(x + w, BAR - q); if (active) c.quadraticCurveTo(x + w, BAR + 1, x + w + q, BAR + 1); else c.lineTo(x + w, BAR + 1); c.fill();
    c.save(); c.beginPath(); c.rect(x, 0, w, BAR); c.clip(); const s = clamp(w / 70) * 54; if (tab.id !== 'home' || t > 10.18) c.drawImage(icon[tab.icon], x + 22, top + 14, s, s); if (open > .02) { c.globalAlpha = open; font(700, 34, -.02); c.fillStyle = tab.on; c.fillText(tab.name, x + 94, top + 53); } c.restore(); }
  c.restore();
}

// --- One moment of the film ---
function frame(context, t) {
  c = context; c.save(); c.imageSmoothingEnabled = true; c.imageSmoothingQuality = 'high'; c.textBaseline = 'alphabetic';
  if (t < TABS[1].at + .7) {
    const flood = inout(seg(t, 6.0, .55)); if (flood < 1) opening(t); if (flood > 0) { c.save(); c.beginPath(); c.arc(960, 560, 1200 * flood, 0, 7); c.clip(); yellow(t); c.restore(); }
    if (t < 6.4 && t < 5.3) icons(t); if (t < 9) c.save(); folder(t); if (t < 9) c.restore(); if (t >= 5.3 && t < 5.9) iconsAbove(t); orOne(t); if (t >= 8) name(t);
  }
  const list = tabs(t); let i = SCENES.findLastIndex(([id]) => t >= T[id]);
  if (i >= 0) {
    const [id, draw] = SCENES[i], from = T[id], k = seg(t, from, .46), tab = list.find(q => q.active);
    if (k < 1 && i > 0) { c.save(); SCENES[i - 1][1](t - T[SCENES[i - 1][0]]); c.restore(); }
    if (k > 0) { c.save(); if (k < 1) { c.beginPath(); c.arc((tab?.x || 0) + (tab?.w || 0) / 2, BAR - 10, 60 + 2200 * k ** 1.7, 0, 7); c.clip(); } draw(t - from); c.restore(); }
  }
  strip(t, list); c.restore();
}
// While they fly, the programs are first in front of the folder and go behind its front only at the end.
function iconsAbove(t) { c.save(); c.beginPath(); c.rect(0, 0, W, 560); c.clip(); icons(t); c.restore(); }
