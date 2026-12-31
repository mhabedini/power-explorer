// A search that works, over the apps and pages of this website. Sums and units count as they do in the app.

(() => {
// --- What there is to find ---

const app = (name, page, icon, about, also) => ({ name, page: `${SITE}${HOME}${page}/`, icon: `${SITE}icons/app-${icon}.svg`, about, also, group: T('Apps') });
const part = (name, page, about, also = '') => ({ name, page: new URL(page, SITE + HOME).href, icon: `${SITE}icons/logo.svg`, about, also, group: T('On this website') });
const things = [
  app(T('Files'), 'file-explorer', 'files', T('Folders in tabs, with previews and undo'), T('explorer folders drives tabs undo فایل پوشه')),
  app(T('Search'), 'file-search', 'search', T('You are here'), T('find names جستجو')),
  app(T('Viewer'), 'file-viewer', 'viewer', T('Photos, documents, books and 3D models'), T('pdf photo picture heic office word excel book epub comic font mail 3d model نمایش عکس')),
  app(T('Video player'), 'video-player', 'video', T('Films, subtitles, and rooms with friends'), T('films movies subtitles watch together friends mkv فیلم ویدیو')),
  app(T('Music player'), 'music-player', 'music', T('Songs, albums and playlists'), T('songs audio albums mp3 flac موزیک آهنگ')),
  app(T('Island'), 'desktop-island', 'island', T('What goes on, always in sight'), T('timer battery bar جزیره')),
  app(T('Download manager'), 'download-manager', 'downloads', T('Links and torrents, also played while they come'), T('torrent magnet downloads دانلود')),
  app(T('Archives'), 'archive-manager', 'archives', T('Opens RAR, 7z, ZIP and more, and packs files'), T('zip rar 7z unpack winrar فشرده')),
  app(T('Wallpapers'), 'daily-wallpapers', 'wallpaper', T('A new picture on your desktop every day'), T('background desktop picture nasa bing پس‌زمینه')),
  app(T('Free up space'), 'free-up-space', 'space', T('Big files, and files that are there twice'), T('big large space drive full clean حجیم')),
  app(T('PC check'), 'used-laptop-check', 'check', T('Is yours healthy? Is a used one worth its price?'), T('laptop computer hardware battery health test used buy sell لپتاپ')),
  part(T('Download Power Explorer'), 'https://github.com/mhabedini/power-explorer/releases/latest/download/PowerExplorerSetup.exe', T('PowerExplorerSetup.exe, 95 MB'), T('setup install get')),
  part(T('How to install it'), 'install/', T('Three steps, and how to update or remove it'), T('setup windows protected')),
  part(T('Privacy'), 'privacy/', T('What stays on your computer, and what goes out'), T('private account data safe')),
  part(T('Find duplicate files'), 'free-up-space/#twice', T('A part of Free up space'), T('repeated copies twice same تکراری')),
  part(T('All the apps'), '#apps', T('On the home page'), T('list')),
  part(T('What the search finds'), 'file-search/#finds', T('On this page'), T('files folders sums units')),
  { name: T('Shut down the computer'), about: T('Asks once more first'), also: T('turn power off خاموش'), group: T('Things to do'), sign: '⏻', grave: true },
];

// --- Sums, as in the app: "200 + 10%" is 220 ---

const digits = text => text.replace(/[۰-۹]/g, d => d.charCodeAt(0) - 0x6F0).replace(/×/g, '*').replace(/÷/g, '/').replace(/−/g, '-');
const figure = value => new Intl.NumberFormat('en', { maximumFractionDigits: Math.min(10, Math.max(0, 13 - Math.floor(Math.log10(Math.abs(value) || 1)))) }).format(value);

function sum(typed) {
  let left = typed.replace(/\s+/g, '').replace(/=$/, '').replace(/(\d),(?=\d{3}(\D|$))/g, '$1');
  if (!/[+*/^%(]|.-|^sqrt/.test(left)) return;
  const take = sign => left.startsWith(sign) && (left = left.slice(sign.length), true);
  const plain = ([value, percent]) => percent ? value / 100 : value;
  const total = () => {
    let [all, percent] = product();
    for (;;) {
      const way = take('+') ? 1 : take('-') ? -1 : 0;
      if (!way) return percent ? all / 100 : all;
      if (percent) [all, percent] = [all / 100, false];
      const [value, ofAll] = product();
      all += way * (ofAll ? all * value / 100 : value);
    }
  };
  const product = () => {
    let all = power();
    for (;;) {
      const divide = !take('*') && take('/');
      if (!divide && typedBefore() !== '*' && !left.startsWith('(')) return all;
      const value = plain(power());
      all = [divide ? plain(all) / value : plain(all) * value, false];
    }
  };
  let whole = left;
  const typedBefore = () => whole[whole.length - left.length - 1];
  const power = () => {
    if (take('-')) { const [value, percent] = power(); return [-value, percent]; }
    if (take('+')) return power();
    let base = one();
    if (take('^')) base **= plain(power());
    return [base, take('%')];
  };
  const one = () => {
    if (take('sqrt')) return Math.sqrt(one());
    if (take('pi')) return Math.PI;
    if (take('(')) { const all = total(); if (!take(')') && left) throw 0; return all; }
    const [number] = left.match(/^(\d+\.?\d*|\.\d+)/) ?? [];
    if (!number) throw 0;
    left = left.slice(number.length);
    return +number;
  };
  try {
    const all = total();
    if (!left && Number.isFinite(all)) return figure(all);
  } catch { /* Not a sum. */ }
}

const kinds = [
  [['m meter meters', 1, 'ft'], ['km kilometers کیلومتر', 1000, 'mi'], ['cm centimeters سانت', .01, 'in'], ['mm', .001, 'in'], ['mi mile miles مایل', 1609.344, 'km'], ['yd yards', .9144, 'm'], ['ft foot feet فوت', .3048, 'm'], ['in inch inches اینچ', .0254, 'cm']],
  [['kg kilo kilos کیلو', 1, 'lb'], ['g gram grams گرم', .001, 'oz'], ['t ton tons تن', 1000, 'lb'], ['lb lbs pound pounds پوند', .45359237, 'kg'], ['oz ounces', .028349523125, 'g']],
  [['l liter liters لیتر', 1, 'gal'], ['ml', .001, 'gal'], ['gal gallons گالن', 3.785411784, 'l']],
  [['km/h kmh', 1, 'mph'], ['mph', 1.609344, 'km/h'], ['m/s', 3.6, 'km/h'], ['kn knots', 1.852, 'km/h']],
  [['mb', 1, 'gb'], ['kb', 1 / 1024, 'mb'], ['gb', 1024, 'mb'], ['tb', 1048576, 'gb']],
  [['min minutes دقیقه', 1, 'h'], ['s sec seconds ثانیه', 1 / 60, 'min'], ['h hour hours ساعت', 60, 'min'], ['day days روز', 1440, 'h'], ['week weeks هفته', 10080, 'day']],
];
const shown = name => /^([kmgt]b|l)$/.test(name) ? name.toUpperCase() : name;

function unit(typed) {
  const [, number, from, to] = typed.toLowerCase().match(/^(-?[\d.,]+)\s*°?([^\s\d.,]+)(?:\s+(?:to|in|as|به|=)\s+°?(\S+))?$/) ?? [];
  if (!from) return;
  const value = +number.replaceAll(',', '');
  if (!Number.isFinite(value)) return;
  if (/^[cfk]$/.test(from)) {
    const goal = to ?? (from === 'c' ? 'f' : 'c');
    const celsius = { f: (value - 32) / 1.8, k: value - 273.15, c: value }[from];
    const heat = { f: celsius * 1.8 + 32, k: celsius + 273.15, c: celsius }[goal];
    return heat === undefined ? undefined : `${figure(Math.round(heat * 100) / 100)} °${goal.toUpperCase()}`;
  }
  const has = name => ([names]) => names.split(' ').includes(name);
  const kind = kinds.find(k => k.some(has(from)));
  const a = kind?.find(has(from)), b = kind?.find(has(to ?? a[2]));
  if (!b) return;
  const all = value * a[1] / b[1];
  return `${figure(+all.toPrecision(5))} ${shown(b[0].split(' ')[0])}`;
}

// --- The bar ---

const input = document.getElementById('find-in');
const list = document.getElementById('find-list');
let found = [], at = 0, sure = false;

const safe = text => text.replace(/[&<>"]/g, c => `&#${c.charCodeAt(0)};`);
/** The name with the typed parts set off. */
function marked(name, words) {
  const on = Array(name.length).fill(false);
  for (const word of words) {
    const start = name.toLowerCase().indexOf(word);
    if (start >= 0) on.fill(true, start, start + word.length);
  }
  return [...name].map((c, i) => on[i] ? `<mark>${safe(c)}</mark>` : safe(c)).join('').replaceAll('</mark><mark>', '');
}

function look() {
  const typed = digits(input.value.trim()), words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  // Where a comma stands before the decimals, it is one here, too.
  const figures = MARKS[0] === ',' ? typed.replace(/[.,]/g, sign => sign === ',' ? '.' : ',') : typed.replace(/٫/g, '.').replace(/٬/g, ',');
  const answer = typed && (sum(figures) ?? unit(figures));
  const score = thing => {
    const name = thing.name.toLowerCase(), all = `${name} ${thing.also}`.toLowerCase();
    if (!words.every(word => all.includes(word))) return 0;
    return 1 + words.reduce((sum, word) => sum + (name.startsWith(word) ? 3 : name.includes(` ${word}`) ? 2 : name.includes(word) ? 1 : 0), 0);
  };
  found = answer ? [{ name: N(answer), about: input.value.trim(), group: T('Answer'), sign: '=', copy: answer }]
    : things.map(thing => [score(thing), thing]).filter(([points]) => points).sort((a, b) => b[0] - a[0]).slice(0, words.length ? 6 : 5).map(([, thing]) => thing);
  at = 0;
  sure = false;
  draw(words, words.length > 0);
}

function draw(words = [], best) {
  let group = '';
  list.innerHTML = found.map((thing, i) => {
    const title = !words.length && !thing.copy ? T('All apps') : best && !i && !thing.copy ? T('Best match') : thing.group;
    const head = title === group ? '' : `<h4 role="presentation">${title}</h4>`;
    group = title;
    const sign = thing.icon ? `<img src="${thing.icon}" width="34" height="34" alt="">` : `<i aria-hidden="true">${thing.sign}</i>`;
    const about = thing.grave && sure ? T('This page cannot do that. In the app, the second Enter would.') : thing.about;
    return `${head}<div role="option" id="find-${i}" aria-selected="${i === at}">${sign}<span class="${thing.copy ? 'big' : ''}" dir="auto">${marked(thing.name, words)}<small>${safe(about)}</small></span></div>`;
  }).join('') || `<h4>${T('Nothing here has that name. On your computer it would look through all your drives.')}</h4>`;
  if (found.length) input.setAttribute('aria-activedescendant', `find-${at}`); else input.removeAttribute('aria-activedescendant');
}
const typedWords = () => digits(input.value.trim()).toLowerCase().split(/\s+/).filter(Boolean);
function choose(to) {
  if (!found.length) return;
  at = (to + found.length) % found.length;
  sure = false;
  draw(typedWords(), typedWords().length > 0);
  const row = list.querySelector('[aria-selected="true"]');
  list.scrollTop = at ? Math.min(row.offsetTop - list.offsetTop - 40, Math.max(list.scrollTop, row.offsetTop - list.offsetTop + row.offsetHeight + 8 - list.clientHeight)) : 0;
}
function open() {
  const thing = found[at];
  if (!thing) return;
  if (thing.page) { location.href = address(thing.page); return; }
  if (thing.grave) { sure = true; draw(typedWords(), true); return; }
  navigator.clipboard?.writeText(thing.copy.replaceAll(',', '')).then(() => { list.querySelector('small').textContent = T('Copied'); }, () => {});
}

input.addEventListener('input', look);
input.addEventListener('keydown', event => {
  if (event.key === 'ArrowDown') choose(at + 1);
  else if (event.key === 'ArrowUp') choose(at - 1);
  else if (event.key === 'Enter') open();
  else if (event.key === 'Escape') { input.value = ''; look(); }
  else return;
  event.preventDefault();
});
list.addEventListener('mousedown', event => event.preventDefault());
list.addEventListener('click', event => {
  const row = event.target.closest('[role="option"]');
  if (row) { at = +row.id.slice(5); open(); }
});

// The examples are typed letter by letter, and the first one by itself.
let hand = 0;
function type(text) {
  const mine = ++hand;
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) { input.value = text; return look(); }
  const step = n => {
    if (mine !== hand) return;
    input.value = text.slice(0, n);
    look();
    if (n < text.length) setTimeout(step, 70, n + 1);
  };
  step(1);
}
input.addEventListener('beforeinput', () => hand++);
document.querySelectorAll('[data-try]').forEach(button => button.addEventListener('click', () => {
  type(button.dataset.try);
  if (matchMedia('(pointer: fine)').matches) input.focus({ preventScroll: true });
}));
look();
setTimeout(() => { if (!input.value && document.activeElement !== input) type(T('files')); }, 900);
})();
