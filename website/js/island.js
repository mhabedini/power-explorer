// The Island of this page. It shows what the part in view is about, runs a real timer, and keeps the names of files.

(() => {
const isle = document.getElementById('isle'), shape = isle.firstElementChild;
const [glance, say, inside, count, rest, kept, names, heard] = ['glance', 'say', 'inside', 'count', 'rest', 'kept', 'names', 'heard'].map(id => document.getElementById(id));

const clock = () => new Date().toLocaleTimeString(HOME ? document.documentElement.lang : [], { hour: 'numeric', minute: '2-digit' });
const time = seconds => { const whole = Math.ceil(seconds); return N(`${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`); };
const text = (title, more) => `<span>${title}<small>${more}</small></span>`;
const ring = (part, colour) => `<svg class="ring" viewBox="0 0 24 24" style="color:${colour}"><circle cx="12" cy="12" r="9.5"/><circle cx="12" cy="12" r="9.5" pathLength="100" stroke-dasharray="${part * 100} 100"/></svg>`;
const sign = (path, colour) => `<svg viewBox="0 0 24 24" style="color:${colour}"><path d="${path}"/></svg>`;
const folder = sign('M3 6.5h6l2 2.5h10v10H3z', '#ffd36b');

/** What the Island says in each part of the page. */
const words = {
  hello: () => text(clock(), T('Your screen begins here')),
  song: () => `<img src="${SITE}img/cover-evening-by-the-sea.webp" alt="">${text('Evening by the Sea', 'The Lighthouse Trio')}<span class="bars"><u></u><u></u><u></u></span>`,
  download: () => ring(.62, '#5cb8ff') + text(T('{}%', 62), T('Holiday film 2160p.mkv')),
  timer: () => sign('M12 8v5l3 2M12 4a9 9 0 1 0 .01 0M9.5 1.5h5', '#ffb648') + text(T('Timer'), T('Point here to start one')),
  files: () => folder + text(T('Drop files here'), T('Only their names are kept')),
  battery: () => sign('M3 8h15v8H3zM21 11v2M6 11v2', '#ffb648') + text(T('{}%', 14), T('The battery is almost empty')),
  night: () => text(clock(), T('Good night')),
};

let part = 'hello', grown = false, open = false, files = [], until = 0, held = 0, long = 0, shrink, wait;
const runs = () => until || held;
const remains = () => held || Math.max(0, (until - Date.now()) / 1000);

function fit() {
  const { offsetWidth: w, offsetHeight: h } = open ? inside : say;
  shape.style.width = `${w}px`;
  shape.style.height = `${open ? h : grown ? h : 38}px`;
}
function draw() {
  // What really goes on comes before what the page tells.
  say.innerHTML = runs() ? ring(remains() / long, '#ffb648') + text(time(remains()), held ? T('Timer, paused') : T('Timer'))
    : files.length ? folder + text(files.length === 1 ? T('1 file') : T('{} files', files.length), T('Kept at hand')) : words[part]();
  isle.classList.toggle('grown', grown);
  fit();
}
/** Grows for a moment, as when something happens. */
function grow(long = 2600) {
  clearTimeout(shrink);
  say.classList.add('out');
  setTimeout(() => { grown = true; draw(); say.classList.remove('out'); }, 150);
  shrink = setTimeout(() => { grown = false; draw(); }, long + 150);
}

function show(on) {
  clearTimeout(wait);
  if (open === on) return;
  open = on;
  isle.classList.toggle('open', on);
  isle.classList.remove('rings');
  inside.inert = !on;
  glance.setAttribute('aria-expanded', on);
  document.getElementById('hour').textContent = clock();
  document.getElementById('day').textContent = new Date().toLocaleDateString(HOME ? document.documentElement.lang : 'en-GB', { weekday: 'long', day: 'numeric', month: 'long' });
  if (!on) grown = false;
  draw();
}
const list = () => {
  count.hidden = !runs();
  kept.hidden = !files.length;
  names.textContent = files.join(', ');
  document.getElementById('hold').textContent = held ? T('Go on') : T('Pause');
  rest.textContent = time(remains());
};

// --- The timer ---

function begin(minutes) {
  long = minutes * 60;
  held = 0;
  until = Date.now() + long * 1000;
  isle.classList.remove('rings');
  list();
  show(false);
  grow();
}
setInterval(() => {
  if (!runs()) { if (!open && !grown && !files.length && (part === 'hello' || part === 'night')) draw(); return; }
  if (until && !remains()) {
    until = 0;
    list();
    grown = true;
    clearTimeout(shrink);
    say.innerHTML = sign('M6 17V11a6 6 0 0 1 12 0v6l1.5 2h-15zM10 21.5h4', '#ffb648') + text(T('Time is up'), T('Click to stop'));
    isle.classList.add('rings', 'grown');
    heard.textContent = T('Time is up');
    return open ? show(false) : fit();
  }
  rest.textContent = time(remains());
  if (!open) draw();
}, 500);

const acts = {
  more() { long += 60; if (held) held += 60; else until += 60000; },
  hold() { if (held) { until = Date.now() + held * 1000; held = 0; } else { held = remains(); until = 0; } },
  stop() { until = held = 0; },
  forget() { files = []; },
  three() { keep([T('Trip plan.docx'), T('Lighthouse at dusk.jpg'), T('Budget.xlsx')]); },
};
document.addEventListener('click', event => {
  const { do: act, min } = event.target.closest('[data-do], [data-min]')?.dataset ?? {};
  if (min) begin(+min);
  if (!act) return;
  acts[act]();
  list();
  if (open) { fit(); if (act === 'stop' || act === 'forget') inside.querySelector('[data-min]').focus({ preventScroll: true }); } else draw();
});

// --- Files ---

function keep(more) {
  files = [...new Set([...files, ...more])].slice(0, 99);
  heard.textContent = T('The Island keeps {}', files.join(', '));
  list();
  grow();
}
let over = 0;
const drags = event => event.dataTransfer?.types.includes('Files');
addEventListener('dragenter', event => { if (drags(event) && !over++) { isle.classList.add('wants'); clearTimeout(shrink); grown = true; say.innerHTML = folder + text(T('Keep here'), T('Let go to put them down')); isle.classList.add('grown'); fit(); } });
addEventListener('dragleave', event => { if (drags(event) && !--over) { isle.classList.remove('wants'); grown = false; draw(); } });
addEventListener('dragover', event => { if (drags(event)) event.preventDefault(); });
addEventListener('drop', event => {
  if (!drags(event)) return;
  event.preventDefault();
  over = 0;
  isle.classList.remove('wants');
  // Anywhere on the page will do: the shape is small, and a miss would open the file in the browser.
  keep([...event.dataTransfer.files].map(file => file.name));
});

// --- Opening and pulling ---

let pull;
const at = name => parseFloat(isle.style.getPropertyValue(name)) || 0;
const bar = () => parseFloat(getComputedStyle(isle).insetBlockStart) || 0;
function place(x, y) {
  isle.style.setProperty('--x', `${x}px`);
  isle.style.setProperty('--y', `${y}px`);
  isle.classList.toggle('free', y > 0);
  isle.classList.toggle('low', y > innerHeight / 2 - bar());
}
glance.addEventListener('pointerdown', event => { pull = { from: event, x: at('--x'), y: at('--y'), far: false }; glance.setPointerCapture(event.pointerId); });
glance.addEventListener('pointermove', event => {
  if (!pull) return;
  const across = event.clientX - pull.from.clientX, down = event.clientY - pull.from.clientY;
  if (!pull.far && Math.hypot(across, down) < 7) return;
  pull.far = true;
  if (open) show(false);
  clearTimeout(wait);
  isle.classList.add('pulled');
  const most = Math.max(0, innerWidth / 2 - 210), lowest = innerHeight - bar() - 50;
  const y = Math.max(0, Math.min(lowest, pull.y + down));
  // The edge holds on to it a little, and only there it hangs. In the lower half it opens upwards.
  place(Math.max(-most, Math.min(most, pull.x + across)), y < 16 ? 0 : y);
});
const drop = () => { isle.classList.remove('pulled'); setTimeout(() => { pull = undefined; }); };
glance.addEventListener('pointerup', drop);
glance.addEventListener('pointercancel', drop);
glance.addEventListener('click', () => { if (!pull?.far) show(!open || pointed); });
// The mouse opens it by pointing, as in the app. A click then leaves it open.
let pointed = false;
isle.addEventListener('pointerenter', event => { if (event.pointerType === 'mouse') { clearTimeout(wait); wait = setTimeout(() => { if (!pull?.far) { pointed = true; show(true); } }, 140); } });
isle.addEventListener('pointerleave', event => { if (event.pointerType === 'mouse') { clearTimeout(wait); wait = setTimeout(() => { pointed = false; show(false); }, 350); } });
isle.addEventListener('focusout', event => { if (event.relatedTarget && !isle.contains(event.relatedTarget)) show(false); });
addEventListener('keydown', event => { if (event.key === 'Escape' && open) { if (inside.contains(document.activeElement)) glance.focus(); show(false); } });
addEventListener('pointerdown', event => { if (open && !isle.contains(event.target)) show(false); });
addEventListener('resize', () => { place(0, 0); fit(); });

// --- The part in view ---

const seen = new IntersectionObserver(all => {
  for (const one of all) if (one.isIntersecting && one.target.dataset.peek !== part) {
    part = one.target.dataset.peek;
    if (!runs() && !files.length && !open && !isle.classList.contains('rings')) grow();
  }
}, { rootMargin: '-50% 0px -50% 0px' });
document.querySelectorAll('[data-peek]').forEach(section => seen.observe(section));
list();
draw();
document.fonts.ready.then(() => { draw(); setTimeout(grow, 700); });
})();
