// The lighthouse that can be turned, and the question whether a file can be opened.

(() => {
// --- The model. Its 1774 triangles are painted from the back to the front, so no 3D library is needed ---

const canvas = document.getElementById('model');
const paint = canvas.getContext('2d');
const { points, colours, faces } = tower;
const count = points.length / 3, many = faces.length / 4;
const rgb = colours.map(c => [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)));
const flat = new Float32Array(count * 3), order = Array.from({ length: many }, (_, i) => i), depth = new Float32Array(many);
const start = { turn: -.5, tip: .2, size: 1 };
const sides = { 1: [0, 0], 2: [Math.PI, 0], 3: [Math.PI / 2, 0], 4: [-Math.PI / 2, 0], 5: [0, Math.PI / 2], 6: [0, -Math.PI / 2] };
const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
let { turn, tip, size } = start, edges = false, goal, touched = false, seen = false, waiting = false, before = 0;

function draw() {
  const sharp = Math.min(2, devicePixelRatio), w = canvas.clientWidth, h = canvas.clientHeight;
  if (canvas.width !== Math.round(w * sharp)) [canvas.width, canvas.height] = [w * sharp, h * sharp].map(Math.round);
  paint.setTransform(sharp, 0, 0, sharp, canvas.width / 2, canvas.height / 2);
  paint.clearRect(-w / 2, -h / 2, w, h);
  const scale = Math.min(h / 100, w / 78) * size;
  const [ct, st, cp, sp] = [Math.cos(turn), Math.sin(turn), Math.cos(tip), Math.sin(tip)];
  for (let i = 0; i < count; i++) {
    const x = points[i * 3], y = points[i * 3 + 1], z = points[i * 3 + 2] - 35;
    const a = x * ct - y * st, b = x * st + y * ct, far = b * cp - z * sp;
    const near = 260 / (260 + far);
    flat[i * 3] = a * scale * near;
    flat[i * 3 + 1] = -(z * cp + b * sp) * scale * near;
    flat[i * 3 + 2] = far;
  }
  // The lamp stands on its gallery, so from above it is always painted after it.
  for (let f = 0; f < many; f++) depth[f] = flat[faces[f * 4] * 3 + 2] + flat[faces[f * 4 + 1] * 3 + 2] + flat[faces[f * 4 + 2] * 3 + 2] - (faces[f * 4 + 3] === 4 && tip > 0 ? 18 : 0);
  order.sort((a, b) => depth[b] - depth[a]);
  paint.lineJoin = 'round';
  paint.lineWidth = edges ? .8 : .6;
  for (const f of order) {
    const [i, j, k, c] = [faces[f * 4] * 3, faces[f * 4 + 1] * 3, faces[f * 4 + 2] * 3, faces[f * 4 + 3]];
    const ux = flat[j] - flat[i], uy = flat[j + 1] - flat[i + 1], vx = flat[k] - flat[i], vy = flat[k + 1] - flat[i + 1];
    const uz = (flat[j + 2] - flat[i + 2]) * scale, vz = (flat[k + 2] - flat[i + 2]) * scale;
    let [nx, ny, nz] = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
    const long = Math.hypot(nx, ny, nz) || 1;
    // Always the side that is turned to the eye.
    const flip = nz > 0 ? -1 : 1;
    const light = Math.max(0, (nx * -.45 + ny * -.62 + nz * -.64) * flip / long);
    const tone = c === 4 ? 1 : .56 + .5 * light;
    const colour = `rgb(${rgb[c].map(v => Math.min(255, v * tone) | 0)})`;
    paint.beginPath();
    paint.moveTo(flat[i], flat[i + 1]);
    paint.lineTo(flat[j], flat[j + 1]);
    paint.lineTo(flat[k], flat[k + 1]);
    paint.closePath();
    paint.fillStyle = colour;
    paint.fill();
    paint.strokeStyle = edges ? 'rgb(29 17 69 / .45)' : colour;
    paint.stroke();
  }
}

/** Turns slowly until somebody touches it, and goes to a chosen side in a short curve. */
function step(time) {
  waiting = false;
  const passed = Math.min(50, time - before);
  before = time;
  if (goal) {
    const way = 1 - Math.exp(-passed / 90);
    turn += (goal.turn - turn) * way; tip += (goal.tip - tip) * way; size += (goal.size - size) * way;
    if (Math.abs(goal.turn - turn) + Math.abs(goal.tip - tip) + Math.abs(goal.size - size) < .002) { ({ turn, tip, size } = goal); goal = undefined; }
  } else if (!touched && !calm) turn += passed * .00032;
  draw();
  if (seen && (goal || !touched && !calm)) wake();
}
function wake() { if (!waiting) { waiting = true; requestAnimationFrame(step); } }
function go(to) {
  touched = true;
  const round = Math.PI * 2, want = { turn, tip, size, ...to };
  want.turn = turn + ((want.turn - turn) % round + round * 1.5) % round - round / 2;
  if (calm) { ({ turn, tip, size } = want); draw(); } else { goal = want; before = performance.now(); wake(); }
}
const acts = {
  e() { edges = !edges; document.querySelector('[data-act="e"]').setAttribute('aria-pressed', edges); touched = true; draw(); },
  0: () => go(start),
};
const face = key => go({ turn: sides[key][0], tip: sides[key][1] });
const zoom = by => go({ size: Math.min(3, Math.max(.6, (goal?.size ?? size) * by)) });

let held;
canvas.addEventListener('pointerdown', event => { held = [event.clientX, event.clientY]; canvas.setPointerCapture(event.pointerId); touched = true; goal = undefined; });
canvas.addEventListener('pointermove', event => {
  if (!held) return;
  turn += (event.clientX - held[0]) * .009;
  tip = Math.max(-1.57, Math.min(1.57, tip + (event.clientY - held[1]) * .007));
  held = [event.clientX, event.clientY];
  draw();
});
for (const end of ['pointerup', 'pointercancel']) canvas.addEventListener(end, () => { held = undefined; });
canvas.addEventListener('dblclick', acts[0]);
canvas.addEventListener('keydown', event => {
  const { key } = event;
  const by = { ArrowLeft: { turn: -.3 }, ArrowRight: { turn: .3 }, ArrowUp: { tip: -.2 }, ArrowDown: { tip: .2 } }[key];
  if (event.ctrlKey || event.altKey || event.metaKey) return;
  if (by) go({ turn: (goal?.turn ?? turn) + (by.turn ?? 0), tip: Math.max(-1.57, Math.min(1.57, (goal?.tip ?? tip) + (by.tip ?? 0))) });
  else if (sides[key]) face(key);
  else if (acts[key.toLowerCase()]) acts[key.toLowerCase()]();
  else if (key === '+' || key === '=') zoom(1.2);
  else if (key === '-') zoom(1 / 1.2);
  else return;
  event.preventDefault();
});
document.querySelector('.model-tools').addEventListener('click', event => {
  const { view, act } = event.target.dataset;
  if (view) face(view); else if (act) acts[act]();
});
new ResizeObserver(() => { canvas.width = 0; draw(); }).observe(canvas);
new IntersectionObserver(([one]) => { seen = one.isIntersecting; before = performance.now(); if (seen) wake(); }).observe(canvas);

// --- Can it open my file? ---

const kinds = [
  [T('a photo or picture'), 'jpg jpeg jpe jfif png apng gif webp bmp dib tif tiff ico cur avif jxl jp2 j2k j2c jpc jpf jpx jxr wdp hdp psd tga dds exr hdr qoi pcx pnm pbm pgm ppm pam pfm sgi ras xbm xpm'],
  [T('a photo of a phone'), 'heic heif hif', T('It needs the codecs of Windows for it.')],
  [T('a RAW photo of a camera'), 'cr2 cr3 crw nef nrw arw srf sr2 dng raf orf rw2 rwl pef srw x3f erf mrw 3fr fff iiq mos mef dcr kdc gpr', T('Most of them hold a JPG that the camera made, and that one is shown when Windows lacks the codec.')],
  [T('a drawing'), 'svg svgz'],
  [T('a PDF'), 'pdf', T('With small pages, chapters and search. It opens where you stopped.')],
  [T('a drawing of Illustrator'), 'ai', T('Unless it is very old.')],
  [T('a letter of Word or LibreOffice'), 'docx docm dotx dotm odt ott rtf', T('For reading. A button opens the real program.')],
  [T('a table of Excel or LibreOffice'), 'xlsx xlsm xltx xltm xlsb xls ods ots', T('With all its sheets. You can sort, search and copy.')],
  [T('slides'), 'pptx pptm ppsx ppsm potx potm odp otp', T('As one long page with headings, pictures and notes.')],
  [T('an old Office file'), 'doc dot ppt pps pot', T('Only its text is shown.')],
  [T('a book'), 'epub kepub fb2 fbz mobi azw azw3 prc', T('Unless it is protected against copying.')],
  [T('a comic'), 'cbz cbr cb7 cbt', T('Page by page, and strips are rolled down.')],
  [T('a web page'), 'html htm xhtml xht shtml mhtml mht', T('No script in it runs.')],
  [T('a mail'), 'eml msg', T('Nothing in it is fetched, so nobody learns that you read it.')],
  [T('a font'), 'ttf otf ttc otc woff woff2', T('With all its signs. You can also install it.')],
  [T('a 3D model'), 'stl obj glb gltf ply 3mf', T('You can turn it like the lighthouse above.')],
  [T('a database of SQLite'), 'db db3 sqlite sqlite3 s3db', T('Its tables open for reading only.')],
  [T('a table'), 'csv tsv tab', T('A click on the name of a column sorts it.')],
  [T('a text to read'), 'txt text log md markdown mdown mkd mdx rst'],
  [T('a text or code'), 'nfo diz asc ans ini cfg conf config cnf properties prefs env editorconfig gitignore gitattributes gitmodules dockerignore npmrc reg inf url desktop service sfv md5 sha1 sha256 sha512 adoc org tex bib json jsonc json5 jsonl ndjson geojson webmanifest map ipynb xml xsd xsl xslt xaml resx csproj vbproj vcxproj props targets sln slnx plist rss atom opml gpx kml yml yaml toml lock srt vtt ass ssa lrc sub m3u m3u8 pls cue css scss sass less js mjs cjs jsx tsx cts vue svelte astro rs py pyw pyi c h cc cpp cxx hh hpp hxx ino cs csx vb fs fsx java kt kts scala groovy gradle go swift dart m mm rb php pl pm lua r jl hs ml clj ex exs erl zig nim pas asm s sh bash zsh fish bat cmd ps1 psm1 psd1 vbs ahk sql graphql gql proto tf cmake mk diff patch'],
];
const elsewhere = [
  ['video-player', T('Video player'), 'mp4 m4v mov mkv webm wmv avi 3gp 3g2 ts m2ts mts mpg mpeg mpe m1v m2v mpv vob evo vro tp trp m2t flv f4v ogv ogm asf rm rmvb divx xvid dv mxf nut mk3d wtv qt nsv amv bik smk roq ivf y4m mjpeg h264 h265 hevc obu insv lrv'],
  ['music-player', T('Music player'), 'mp3 m4a aac flac wav wma ogg opus alac aiff aif ac3 m4b m4r mka oga spx weba ape wv tta tak mpc mp2 mp1 mpa eac3 ec3 dts dtshd thd truehd mlp amr awb au snd ra caf w64 rf64 dsf dff aifc aa3 oma at3 shn voc gsm xwma mod xm s3m it'],
  ['archive-manager', T('Archives'), '7z zip zipx rar tar gz tgz bz2 tbz tbz2 xz txz zst tzst lz4 tlz4 br lzma tlz cab iso wim esd arj lzh lha cpio deb rpm dmg vhd vhdx jar apk xpi cbz cbr cb7 cbt z taz ar xar pkg squashfs swm'],
];
const form = document.getElementById('ask'), field = document.getElementById('ending'), out = document.getElementById('answer');
const holds = end => ([, ends]) => ends.split(' ').includes(end);

function answer(name) {
  const end = name.trim().toLowerCase().split('.').pop().replace(/[^\p{L}\p{N}]/gu, '');
  if (!end) return;
  out.replaceChildren();
  const say = (words, more, no) => out.append(Object.assign(document.createElement('b'), { textContent: words, className: no ? 'no' : '' }), more ?? '');
  const kind = kinds.find(holds(end));
  const other = elsewhere.find(([, , ends]) => ends.split(' ').includes(end));
  if (kind) say(T('Yes. .{} is {}.', end, kind[0]), kind[2]);
  else if (other) {
    const [before, after] = T('It belongs to the app {}, which comes with it.', '\n').split('\n');
    say(T('Yes, .{} opens in another tab.', end), before);
    out.append(Object.assign(document.createElement('a'), { href: `${SITE}${HOME}${other[0]}/`, textContent: other[1] }), after);
  } else say(T('I do not know .{} on this page.', end), T('If it is a text, the Viewer shows it anyway.'), true);
}
form.addEventListener('submit', event => { event.preventDefault(); answer(field.value || field.placeholder); });
out.addEventListener('click', event => { if (event.target.type === 'button') { field.value = event.target.textContent; answer(field.value); } });
form.addEventListener('dragover', event => { event.preventDefault(); form.classList.add('over'); });
form.addEventListener('dragleave', () => form.classList.remove('over'));
form.addEventListener('drop', event => {
  event.preventDefault();
  form.classList.remove('over');
  const [file] = event.dataTransfer.files;
  if (file) { field.value = file.name; answer(file.name); }
});
})();
