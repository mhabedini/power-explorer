// A drive that was made up. What is ticked can be thrown away and brought back.

(() => {
const files = [[T('Summer by the lake, uncut.mov'), 45], ['world.pak', 37], [T('Old phone, March 2023.zip'), 26], [T('Screen recording, 14 May.mov'), 20], [T('Test Windows.vhdx'), 17], ['pagefile.sys', 16, true], ['sounds.pak', 8.5], [T('Old laptop, documents.7z'), 7.2], [T('Northern lights, 4K.mp4'), 6]];
const all = 200, free = 9;
const [heavy, full, room, told, bin] = ['heavy', 'full', 'room', 'told', 'bin'].map(id => document.getElementById(id));
const lock = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 11h14v10H5zM8 11V7.5a4 4 0 0 1 8 0V11"/></svg>';
let gone = [];

heavy.innerHTML = files.map(([name, size, locked], i) => `<li class="${locked ? 'locked' : ''}"><label style="--part:${Math.sqrt(size / 45).toFixed(3)}">${locked ? lock : `<input type="checkbox" value="${i}" aria-label="${T('{}, {}', name, T('{} GB', size))}">`}<b><bdi>${name}</bdi>${locked ? `<small>${T('Belongs to Windows, so it is locked')}</small>` : ''}</b><span>${T('{} GB', size.toFixed(1))}</span></label></li>`).join('');
const boxes = [...heavy.querySelectorAll('input')];
const used = files.reduce((sum, [, size]) => sum + size, 0);
full.innerHTML = `${files.map(([, size]) => `<i style="width:${size / all * 100}%"></i>`).join('')}<i class="rest" style="width:${(all - free - used) / all * 100}%"></i>`;

const chosen = () => boxes.filter(box => box.checked && !gone.includes(+box.value)).map(box => +box.value);
const sum = list => list.reduce((all, i) => all + files[i][1], 0);
const gb = size => T('{} GB', +size.toFixed(1));
function draw() {
  const now = chosen();
  [...full.children].forEach((bar, i) => { if (files[i]) { bar.classList.toggle('chosen', now.includes(i)); bar.style.width = `${gone.includes(i) ? 0 : files[i][1] / all * 100}%`; } });
  [...heavy.children].forEach((row, i) => row.classList.toggle('gone', gone.includes(i)));
  room.textContent = T('{} free of {}', gb(free + sum(gone)), gb(all));
  told.textContent = gone.length ? gone.length === 1 ? T('1 file thrown away, and the Recycle Bin is empty') : T('{} files thrown away, and the Recycle Bin is empty', gone.length)
    : now.length ? now.length === 1 ? T('1 file chosen, {}', gb(sum(now))) : T('{} files chosen, {}', now.length, gb(sum(now))) : T('Nothing chosen yet');
  bin.disabled = !now.length && !gone.length;
  bin.textContent = gone.length ? T('Bring them back') : now.length ? T('Move to the Recycle Bin ({})', gb(sum(now))) : T('Move to the Recycle Bin');
}
heavy.addEventListener('change', () => {
  // After something was thrown away, a new tick begins anew.
  if (gone.length) { const kept = chosen(); gone = []; boxes.forEach(box => { box.checked = kept.includes(+box.value); }); }
  draw();
});
bin.addEventListener('click', () => {
  if (gone.length) { gone = []; boxes.forEach(box => { box.checked = false; }); } else gone = chosen();
  draw();
});
draw();
})();

// Two films as squares. What a way of comparing has read is bright, the rest stays pale.

(() => {
const across = 32, many = 480;
const [one, other] = ['one', 'other'].map(id => document.getElementById(id));
const ways = document.getElementById('ways'), verdict = document.getElementById('verdict');
// Colours like those of a film: they flow, and jump where a scene ends.
const film = Array.from({ length: many }, (_, i) => {
  const scene = [0, 74, 150, 203, 291, 366, 430].findLastIndex(start => i >= start);
  const [hue, light] = [[205, 30], [168, 42], [262, 38], [190, 55], [24, 56], [330, 46], [225, 26]][scene];
  return [hue + 16 * Math.sin(i * 1.7), 48 + 14 * Math.sin(i * .9), light + 9 * Math.sin(i * 2.3 + scene)];
});
const spots = Array.from({ length: 16 }, (_, i) => Math.round(8 + i * 30.9));
const reads = [() => false, i => i < 4 || i >= many - 4, i => i < 4 || i >= many - 4 || spots.includes(i), () => true];
const words = [
  [T('They count as the same'), T('Both have the same name and size. Nothing was read to prove it.')],
  [T('They look the same'), T('The first and the last 4 KB are alike. What lies between was not read.')],
  [T('They still look the same'), T('16 pieces from all over the film are alike, too. The odd one lies between them.')],
  [T('No, they differ'), T('It read all of both, and here is the piece that is not the same.')],
];
let odd = 250, way = -1, upto = 0, over = -1, frame;

function paint(canvas, second) {
  const w = canvas.clientWidth, sharp = Math.min(2, devicePixelRatio), step = w / across, h = step * many / across;
  if (!w) return;
  if (canvas.width !== Math.round(w * sharp)) [canvas.width, canvas.height] = [Math.round(w * sharp), Math.round(h * sharp)];
  canvas.style.height = `${h}px`;
  const pen = canvas.getContext('2d');
  pen.setTransform(sharp, 0, 0, sharp, 0, 0);
  pen.clearRect(0, 0, w, h);
  for (let i = 0; i < many; i++) {
    const [hue, much, light] = film[i], strange = second && i === odd, seen = way < 0 || (reads[way](i) && i < upto);
    pen.globalAlpha = seen || strange && way < 0 ? 1 : .2;
    pen.fillStyle = strange ? '#ff4b2e' : `hsl(${hue} ${much}% ${light}%)`;
    const x = i % across * step, y = Math.floor(i / across) * step, gap = Math.max(1, step * .1);
    pen.beginPath();
    pen.roundRect(x + gap / 2, y + gap / 2, step - gap, step - gap, step * .16);
    pen.fill();
    if (second && (i === over || strange && seen && way >= 0)) { pen.globalAlpha = 1; pen.lineWidth = 3; pen.strokeStyle = '#1d1145'; pen.stroke(); }
  }
}
const draw = () => { paint(one); paint(other, true); };

const finds = () => way >= 0 && reads[way](odd);
function tell(done) {
  const [title, more] = !done ? [T('It is looking …'), T('The bright squares were read.')] : finds() ? [words[3][0], way === 3 ? words[3][1] : T('The odd piece lies just where this way looks. That is luck.')] : words[way];
  verdict.firstElementChild.textContent = title;
  verdict.lastElementChild.textContent = more;
  verdict.classList.toggle('no', done && finds());
}
function compare(to) {
  cancelAnimationFrame(frame);
  way = to;
  [...ways.children].forEach((button, i) => button.setAttribute('aria-pressed', i === way));
  const long = matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : [0, 350, 900, 2000][way], begin = performance.now();
  if (long) tell(false);
  const step = now => {
    upto = long ? Math.min(many, Math.max(0, (now - begin) / long * many)) : many;
    draw();
    if (upto < many) frame = requestAnimationFrame(step); else tell(true);
  };
  step(begin);
}
ways.addEventListener('click', event => { const button = event.target.closest('button'); if (button) compare(+button.dataset.way); });

const place = event => {
  const box = other.getBoundingClientRect(), step = box.width / across;
  return Math.min(many - 1, Math.max(0, Math.floor((event.clientY - box.top) / step) * across + Math.min(across - 1, Math.floor((event.clientX - box.left) / step))));
};
other.addEventListener('pointermove', event => { over = place(event); paint(other, true); });
other.addEventListener('pointerleave', () => { over = -1; paint(other, true); });
other.addEventListener('click', event => { odd = place(event); if (way >= 0) compare(way); else draw(); });
new ResizeObserver(draw).observe(one);
draw();
})();
