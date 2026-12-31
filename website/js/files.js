// A folder that works: choose, open in a tab, look, delete and take back. Nothing outside this page is touched.

(() => {
const kb = size => T('{} KB', size);
const photo = (name, size, img) => ({ name, kind: T('{} file', 'JPG'), size: kb(size), img: `photo-${img}`, icon: 'photo' });
const trip = T('North trip');
const drive = {
  [trip]: [
    { name: T('From Jonas'), folder: true },
    { name: T('From Sara'), folder: true },
    photo(T('Aurora over the bay'), 174, 'aurora-bay'),
    photo(T('Autumn ridge'), 165, 'autumn-ridge'),
    { name: T('Budget'), kind: T('{} file', 'XLSX'), size: kb(2), page: `<table><tr><th>${T('What')}<th>${T('Who paid')}<th>${T('Total')}<tr><td>${T('Cabin by the harbour')}<td>${T('Mina')}<td>${N(590)}<tr><td>${T('Ferry, both ways')}<td>${T('Jonas')}<td>${N(64)}<tr><td>${T('Rental car')}<td>${T('Mina')}<td>${N(312)}<tr><td>${T('Lighthouse tour')}<td>${T('Sara')}<td>${N(28)}<tr><td>${T('Food')}<td>${T('All')}<td>${N(210)}</table>` },
    photo(T('Lighthouse at dusk'), 197, 'lighthouse-dusk'),
    { name: T('Northern route'), kind: T('{} file', 'PDF'), size: kb(268), img: 'view-pdf', at: '62% 40%' },
    { name: T('Packing list'), kind: T('{} file', 'MD'), size: kb(1), page: `<h4>${T('Packing list')}</h4><p>${T('For <b>six days</b> in the north, with one bag each.')}</p><ul><li>☑ ${T('Rain jacket and wool hat')}<li>☑ ${T('Head torch, for the lamp room')}<li>☐ ${T('Binoculars')}<li>☐ ${T('Charger and a long cable')}</ul>` },
    { name: T('Tower model'), kind: T('{} file', 'PLY'), size: kb(90), img: 'app-viewer', at: '50% 60%' },
    { name: T('Trip plan'), kind: T('{} file', 'DOCX'), size: kb(2), page: `<h4>${T('Six days in the north')}</h4><p>${T('We take the evening ferry on Friday and reach the harbour at dawn. The cabin is the second red one, and the key is under the blue boat.')}</p><h4>${T('Day one: the lighthouse')}</h4><p>${T('The keeper opens the tower at ten. It is 142 steps to the lamp room.')}</p>` },
  ],
  [T('From Jonas')]: [photo(T('Last ferry'), 208, 'last-ferry'), photo(T('Red cabins'), 178, 'red-cabins')],
  [T('From Sara')]: [photo(T('Fog on the water'), 163, 'fog-water'), photo(T('Harbour at dawn'), 176, 'harbour-dawn'), photo(T('North shore'), 175, 'north-shore')],
};
const icons = {
  folder: '<path fill="#e8920f" d="M2 6a2 2 0 0 1 2-2h5l2 2.4h9a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z"/><path fill="#ffd25e" d="M2 10a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z"/>',
  photo: '<rect x="3" y="3" width="18" height="18" rx="4" fill="#1fa79c"/><path fill="#bdf3ea" d="M5 17l5-6 4 4 2-2 3 4z"/><circle cx="16" cy="8" r="2" fill="#ffd84f"/>',
  paper: '<path fill="#fff" stroke="#9a9aa6" stroke-width="1.4" d="M5 3.5h9l5 5V20.5H5z"/><path fill="none" stroke="#9a9aa6" stroke-width="1.4" d="M14 3.5v5h5"/>',
};
const line = path => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${path}</svg>`;
const icon = (file, more = '') => `<svg viewBox="0 0 24 24" aria-hidden="true" ${more}>${icons[file.folder ? 'folder' : file.icon ?? 'paper']}</svg>`;

const root = document.getElementById('ex');
root.innerHTML = `
  <div class="ex-tabs"></div>
  <div class="ex-tools">
    <button data-do="up">${line('<path d="M12 20V4M5 11l7-7 7 7"/>')}${T('Up')}</button>
    <div class="ex-path"></div>
    <button data-do="look">${line('<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>')}${T('Look')}</button>
    <button data-do="del">${line('<path d="M4 7h16M10 3h4M6 7l1 14h10l1-14M10 11v6M14 11v6"/>')}${T('Delete')}</button>
    <button data-do="undo">${line('<path d="M8 5L3 10l5 5M3 10h11a6 6 0 0 1 0 12h-3"/>')}${T('Undo')}</button>
  </div>
  <ul class="ex-list" role="listbox" tabindex="0" aria-label="${T('The files in this folder')}"></ul>
  <div class="ex-side" aria-live="polite"></div>
  <div class="ex-foot"></div>`;
const [tabRow, tools, list, side, foot] = root.children;
const path = tools.querySelector('.ex-path');
const button = name => tools.querySelector(`[data-do="${name}"]`);

const look = document.createElement('dialog');
look.className = 'look';
document.body.append(look);

let tabs = [{ folder: trip, at: 5 }], now = 0;
const bin = [];
const here = () => tabs[now];
const files = () => drive[here().folder];
const chosen = () => files()[here().at];

/** What is in a file, as the preview and the large look show it. */
function seen(file, large) {
  if (file.page) return `<div class="ex-see"><div class="page">${file.page}</div></div>`;
  if (file.img) return `<div class="ex-see"><img src="${SITE}img/${file.img}${large ? '' : '-960'}.webp" alt="${file.name}" style="object-position:${file.at ?? '50% 50%'}"></div>`;
  return `<div class="ex-see">${icon(file, 'class="big"')}</div>`;
}

function draw() {
  tabRow.innerHTML = tabs.map((tab, i) => `<span class="${i === now ? 'on' : ''}"><button data-tab="${i}" ${i === now ? 'aria-current="true"' : ''}>${icon({ folder: true })}${tab.folder}</button>${tabs.length > 1 ? `<button data-close="${i}" aria-label="${T('Close {}', tab.folder)}">✕</button>` : ''}</span>`).join('');
  path.innerHTML = `${T('This PC')} <i>›</i> D: ${here().folder === trip ? '' : `<i>›</i> ${trip} `}<i>›</i> <b>${here().folder}</b>`;
  list.innerHTML = files().map((file, i) => `<li role="option" id="ex-${i}" aria-selected="${i === here().at}">${icon(file)}<span>${file.name}</span><span>${file.folder ? T('File folder') : file.kind}</span><span>${file.size ?? ''}</span></li>`).join('');
  const file = chosen();
  if (file) list.setAttribute('aria-activedescendant', `ex-${here().at}`); else list.removeAttribute('aria-activedescendant');
  side.innerHTML = file ? `${seen(file)}<b>${file.name}</b><small>${file.folder ? T('{} pictures', drive[file.name].length) : T('{}, {}', file.kind, file.size)}</small>` : `<small>${T('Nothing is left here. Undo brings it back.')}</small>`;
  foot.innerHTML = `<span>${T('{} things', files().length)}</span>${file ? `<span>${T('1 chosen')}</span>` : ''}`;
  button('up').disabled = here().folder === trip;
  button('look').disabled = button('del').disabled = !file;
  button('undo').disabled = !bin.length;
}
function choose(at) {
  here().at = Math.max(0, Math.min(files().length - 1, at));
  draw();
  // Only the list itself rolls, never the page.
  const row = list.children[here().at];
  if (row) list.scrollTop = Math.min(row.offsetTop - list.offsetTop - 6, Math.max(list.scrollTop, row.offsetTop - list.offsetTop + row.offsetHeight + 6 - list.clientHeight));
}
function show() {
  const file = chosen();
  if (!file) return;
  look.innerHTML = `<header><b>${file.name}</b><button aria-label="${T('Close')}">${line('<path d="M5 5l14 14M19 5L5 19"/>')}</button></header>${seen(file, true)}`;
  look.setAttribute('aria-label', file.name);
  if (!look.open) look.showModal();
}
const acts = {
  up() { const from = here().folder; here().folder = trip; choose(files().findIndex(f => f.name === from)); },
  look: show,
  open(inTab) {
    const file = chosen();
    if (!file?.folder) return show();
    if (inTab) now = tabs.push({ folder: file.name, at: 0 }) - 1; else Object.assign(here(), { folder: file.name, at: 0 });
    draw();
  },
  del() {
    const file = chosen();
    if (!file) return;
    bin.push({ file, folder: here().folder, at: here().at });
    files().splice(here().at, 1);
    choose(here().at);
  },
  undo() {
    const last = bin.pop();
    if (!last) return;
    drive[last.folder].splice(last.at, 0, last.file);
    here().folder = last.folder;
    choose(last.at);
  },
  close(i) { tabs.splice(i, 1); if (now >= tabs.length || i < now) now = Math.max(0, now - 1); draw(); },
};

tools.addEventListener('click', event => {
  const name = event.target.closest('button')?.dataset.do;
  if (!name) return;
  acts[name]();
  if (name !== 'look') list.focus({ preventScroll: true });
});
tabRow.addEventListener('click', event => {
  const { tab, close } = event.target.closest('button')?.dataset ?? {};
  if (close !== undefined) acts.close(+close); else if (tab !== undefined) { now = +tab; draw(); }
});
const row = event => [...list.children].indexOf(event.target.closest('li'));
list.addEventListener('click', event => row(event) >= 0 && choose(row(event)));
list.addEventListener('dblclick', event => row(event) >= 0 && acts.open());
list.addEventListener('auxclick', event => { if (event.button === 1 && row(event) >= 0) { event.preventDefault(); choose(row(event)); acts.open(true); } });
let typed = '', last = 0;
list.addEventListener('keydown', event => {
  const { key, ctrlKey, altKey, metaKey } = event;
  const to = { ArrowDown: here().at + 1, ArrowUp: here().at - 1, Home: 0, End: files().length - 1 }[key];
  if (altKey && key !== 'ArrowUp' || metaKey) return;
  if (altKey || key === 'Backspace') { if (!button('up').disabled) acts.up(); }
  else if (to !== undefined) choose(to);
  else if (key === ' ') show();
  else if (key === 'Enter') acts.open(ctrlKey);
  else if (key === 'Delete') acts.del();
  else if (ctrlKey && key.toLowerCase() === 'z') acts.undo();
  else if (key.length === 1 && !ctrlKey) {
    typed = event.timeStamp - last > 900 ? key : typed + key;
    last = event.timeStamp;
    const at = files().findIndex(f => f.name.toLowerCase().startsWith(typed.toLowerCase()));
    if (at >= 0) choose(at);
  } else return;
  event.preventDefault();
});
look.addEventListener('click', event => (event.target === look || event.target.closest('header button')) && look.close());
look.addEventListener('keydown', event => {
  const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
  if (event.key === ' ') look.close(); else if (step) { choose(here().at + step); show(); } else return;
  event.preventDefault();
});
look.addEventListener('close', () => list.focus({ preventScroll: true }));
draw();
})();
