// The map of a download. Eight connections fill a file of 480 pieces, as the program does it. Nothing is fetched.

(() => {
const map = document.getElementById('map'), pen = map.getContext('2d');
const [pause, cut, again, tell, percent] = ['pause', 'cut', 'again', 'tell', 'percent'].map(id => document.getElementById(id));
const many = 480, size = 420, speed = 21; // MB, and MB a second
let done, lines, state, lost = 0, last = 0, seen = false, over = -1, frame;

/** Gives a connection the largest hole that is left, from its middle on if another one is at work in it. */
function hole(line, from) {
  if (from !== undefined && !done[from]) { line.at = from; return true; }
  let best = -1, most = 0;
  for (let i = 0; i < many;) {
    if (done[i] || lines.some(one => one !== line && one.at === i)) { i++; continue; }
    let end = i;
    while (end < many && !done[end] && !lines.some(one => one !== line && one.at === end)) end++;
    if (end - i > most) {
      most = end - i;
      const busy = i > 0 && lines.some(one => one !== line && one.at === i - 1);
      best = busy ? i + Math.floor((end - i) / 2) : i;
    }
    i = end;
  }
  line.at = best;
  return best >= 0;
}
function begin() {
  done = new Uint8Array(many);
  lines = Array.from({ length: 8 }, (_, i) => ({ at: i * 60, part: 0, pace: .8 + (i * 37 % 10) / 22 }));
  state = 'run';
  words();
}

const columns = () => map.clientWidth > 900 ? 60 : map.clientWidth > 560 ? 40 : 24;
function draw() {
  if (!map.clientWidth) return;
  const sharp = Math.min(2, devicePixelRatio), w = map.clientWidth, across = columns(), step = w / across, h = step * many / across;
  if (map.width !== Math.round(w * sharp) || map.height !== Math.round(h * sharp)) [map.width, map.height, map.style.height] = [Math.round(w * sharp), Math.round(h * sharp), `${h}px`];
  pen.setTransform(sharp, 0, 0, sharp, 0, 0);
  pen.clearRect(0, 0, w, h);
  const gap = Math.max(2, step * .13), side = step - gap;
  const box = (i, colour, part = 1) => {
    pen.fillStyle = colour;
    pen.beginPath();
    pen.roundRect(i % across * step + gap / 2, Math.floor(i / across) * step + gap / 2 + side * (1 - part), side, side * part, side * .2 * Math.min(1, part * 2));
    pen.fill();
  };
  for (let i = 0; i < many; i++) box(i, done[i] ? '#ffc53d' : i === over ? 'rgb(255 255 255 / .42)' : 'rgb(255 255 255 / .17)');
  if (state !== 'done') for (const { at, part } of lines) if (at >= 0) box(at, state === 'run' ? '#fff' : 'rgb(255 255 255 / .55)', Math.max(.12, part));
}
function words() {
  const here = done.reduce((sum, one) => sum + one, 0) + (state === 'done' ? 0 : lines.reduce((sum, one) => sum + (one.at >= 0 ? one.part : 0), 0));
  const mb = Math.min(size, Math.round(here / many * size));
  percent.textContent = T('{}%', Math.floor(here / many * 100));
  tell.textContent = {
    run: T('{} MB of {} MB, {} MB/s, {} s left', mb, size, speed, Math.ceil((size - mb) / speed)),
    pause: T('{} MB of {} MB, paused', mb, size),
    lost: T('{} MB of {} MB, no connection. It tries again by itself', mb, size),
    done: T('All {} MB are here', size),
  }[state];
  pause.textContent = state === 'pause' ? T('Go on') : T('Pause');
  pause.hidden = cut.hidden = state === 'done';
  cut.disabled = state !== 'run';
  again.hidden = state !== 'done';
}

function run(now) {
  frame = 0;
  const passed = Math.min(100, now - last) / 1000;
  last = now;
  if (state === 'lost' && now > lost) state = 'run';
  if (state === 'run') {
    const each = speed / size * many / lines.reduce((sum, one) => sum + (one.at >= 0 ? one.pace : 0), 0);
    for (const line of lines) {
      if (line.at < 0) continue;
      line.part += each * line.pace * passed;
      while (line.part >= 1) {
        done[line.at] = 1;
        line.part--;
        const next = line.at + 1;
        if (next < many && !done[next] && !lines.some(one => one.at === next)) line.at = next;
        else if (!hole(line)) { line.part = 0; break; }
      }
    }
    if (lines.every(one => one.at < 0)) state = 'done';
  }
  draw();
  words();
  wake();
}
function wake() { if (!frame && seen && (state === 'run' || state === 'lost')) frame = requestAnimationFrame(run); }
const go = () => { last = performance.now(); words(); draw(); wake(); };

pause.addEventListener('click', () => { state = state === 'pause' ? 'run' : 'pause'; go(); });
cut.addEventListener('click', () => { state = 'lost'; lost = performance.now() + 3500; go(); pause.focus({ preventScroll: true }); });
again.addEventListener('click', () => { begin(); go(); pause.focus({ preventScroll: true }); });
const place = event => {
  const box = map.getBoundingClientRect(), across = columns(), step = box.width / across;
  return Math.min(many - 1, Math.floor((event.clientY - box.top) / step) * across + Math.min(across - 1, Math.floor((event.clientX - box.left) / step)));
};
map.addEventListener('pointermove', event => { over = place(event); if (!frame) draw(); });
map.addEventListener('pointerleave', () => { over = -1; if (!frame) draw(); });
map.addEventListener('click', event => {
  // Three connections go to that place at once, as the player asks for it.
  let at = place(event);
  for (const line of lines.slice(0, 3)) {
    while (at < many && (done[at] || lines.some(one => one.at === at))) at++;
    if (at < many && state !== 'done') { line.part = 0; line.at = at; at += 6; }
  }
  if (!frame) draw();
});

begin();
new ResizeObserver(draw).observe(map);
new IntersectionObserver(([one]) => { seen = one.isIntersecting; if (seen) go(); }, { threshold: .25 }).observe(map);
})();
