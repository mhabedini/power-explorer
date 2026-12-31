// The laptop at the top. It listens to the keyboard, the touchpad and the eyes of the visitor.

(() => {
const $ = id => document.getElementById(id);
const [board, pad, tries, answer, colours, hint] = ['board', 'pad', 'tries', 'answer', 'colours', 'hint'].map($);
const said = {};

// Each key: what is written on it, the name that the browser gives it, and how wide it is.
const letters = text => [...text].map(letter => [letter, `Key${letter}`]);
const rows = [
  [['Esc', 'Escape'], ...Array.from({ length: 12 }, (_, i) => [`F${i + 1}`, `F${i + 1}`]), ['Del', 'Delete']],
  [['`', 'Backquote'], ...[...'1234567890'].map(n => [n, `Digit${n}`]), ['-', 'Minus'], ['=', 'Equal'], ['Backspace', 'Backspace', 2]],
  [['Tab', 'Tab', 1.5], ...letters('QWERTYUIOP'), ['[', 'BracketLeft'], [']', 'BracketRight'], ['\\', 'Backslash', 1.5]],
  [['Caps', 'CapsLock', 1.8], ...letters('ASDFGHJKL'), [';', 'Semicolon'], ['\'', 'Quote'], ['Enter', 'Enter', 2.2]],
  [['Shift', 'ShiftLeft', 2.4], ...letters('ZXCVBNM'), [',', 'Comma'], ['.', 'Period'], ['/', 'Slash'], ['Shift', 'ShiftRight', 2.6]],
  [['Ctrl', 'ControlLeft', 1.3], ['Win', 'MetaLeft', 1.1], ['Alt', 'AltLeft', 1.1], ['Space', 'Space', 6], ['Alt', 'AltRight', 1.1], ['←', 'ArrowLeft'], ['↑', 'ArrowUp'], ['↓', 'ArrowDown'], ['→', 'ArrowRight']],
];
const keys = new Map();
for (const row of rows) {
  const line = document.createElement('div');
  for (const [text, code, wide = 1] of row) {
    const key = document.createElement('kbd');
    key.textContent = text;
    key.style.setProperty('--wide', wide);
    key.classList.toggle('long', text.length > 1);
    key.dataset.code = code;
    keys.set(code, key);
    line.append(key);
  }
  board.append(line);
}
const cells = Array.from({ length: 98 }, () => pad.appendChild(document.createElement('i')));

for (const row of tries.children) for (const [say, text] of [['yes', T('It works')], ['no', T('Problem')]]) {
  const button = document.createElement('button');
  button.className = 'go pale';
  button.textContent = text;
  button.dataset.say = say;
  button.setAttribute('aria-label', `${row.querySelector('b').textContent}: ${text}`);
  button.setAttribute('aria-pressed', false);
  button.onclick = () => judge(row.dataset.try, said[row.dataset.try] === say ? undefined : say);
  row.append(button);
}

// The same rules as in the program: a bad screen costs more than it is worth, the rest is a matter of price.
function judge(what, say) {
  said[what] = say;
  for (const button of tries.querySelectorAll(`[data-try="${what}"] [data-say]`)) button.setAttribute('aria-pressed', button.dataset.say === say);
  const all = ['keys', 'pad', 'screen'].map(name => said[name]), left = all.filter(one => !one).length, bad = all.filter(one => one === 'no').length;
  const points = bad === 1 ? T('1 point') : T('{} points', bad);
  const [kind, title, more] = said.screen === 'no' ? ['is-bad', T('Do not buy it as it is'), T('It has a fault that is costly or impossible to repair.')]
    : left ? ['', T('Not finished yet'), `${left === 1 ? T('1 check to go.') : T('{} checks to go.', left)}${bad ? ` ${T('{} to discuss so far.', points)}` : ''}`]
    : bad ? ['is-fair', T('Agree on the price first'), T('It works, with {} to discuss.', points)]
    : ['is-good', T('Good to buy'), T('Nothing wrong was found in these three. In the program, fifteen more follow.')];
  answer.className = `answer ${kind}`.trim();
  answer.firstElementChild.textContent = title;
  answer.lastElementChild.textContent = more;
}

function tell() {
  const seen = board.querySelectorAll('.seen').length, part = Math.floor(pad.querySelectorAll('.on').length / cells.length * 100);
  $('keys-told').textContent = seen === keys.size ? T('All {} keys work', seen) : seen ? T('{} of {} keys. Press each one once', seen, keys.size) : T('Press every key once, all {} of them', keys.size);
  $('pad-told').textContent = part === 100 ? T('It feels every spot') : part ? T('{}% coloured', part) : T('Colour in the pad with your finger or the mouse');
  if (seen === keys.size && !said.keys) judge('keys', 'yes');
  if (part === 100 && !said.pad) judge('pad', 'yes');
}
const press = key => { if (!key) return; key.classList.add('seen', 'down'); tell(); };
const lift = () => board.querySelectorAll('.down').forEach(key => key.classList.remove('down'));

addEventListener('keydown', event => {
  if (!colours.hidden) return;
  press(keys.get(event.code));
  // Only while the keyboard was chosen does the page hold back what the keys would do. Tab still leads out.
  if (document.activeElement === board && event.code !== 'Tab') event.preventDefault();
});
addEventListener('keyup', event => {
  keys.get(event.code)?.classList.remove('down');
  if (document.activeElement === board && event.code !== 'Tab') event.preventDefault();
});
addEventListener('blur', lift);
board.addEventListener('pointerdown', event => press(event.target.closest('kbd')));
addEventListener('pointerup', lift);
addEventListener('pointercancel', lift);

let last;
pad.addEventListener('pointerleave', () => { last = undefined; });
pad.addEventListener('pointerdown', colour);
pad.addEventListener('pointermove', colour);
function colour(event) {
  const box = pad.getBoundingClientRect();
  for (const point of event.getCoalescedEvents?.().concat(event) ?? [event]) {
    const now = [(point.clientX - box.left) / box.width * 14, (point.clientY - box.top) / box.height * 7];
    const from = last ?? now, steps = Math.ceil(Math.hypot(now[0] - from[0], now[1] - from[1]) * 3) || 1;
    for (let i = 1; i <= steps; i++) {
      const [x, y] = [0, 1].map(axis => Math.floor(from[axis] + (now[axis] - from[axis]) * i / steps));
      if (x >= 0 && x < 14 && y >= 0 && y < 7) cells[y * 14 + x].classList.add('on');
    }
    last = now;
  }
  tell();
}

const steps = [
  ['#000', T('Black: look for bright dots, and light leaking in at the edges. Click for the next one, Esc to stop')],
  ['#fff', T('White: look for dark dots, stains and dim corners')],
  ['#f00', T('Red: look for dots of another colour')],
  ['#0f0', T('Green: look for dots of another colour')],
  ['#00f', T('Blue: look for dots of another colour')],
  ['#808080', T('Grey: look for burnt-in shapes and blotches')],
  ['bands', T('Gradients: each should be smooth, without steps or tint')],
  ['grid', T('Grid: lines should be straight, sharp and complete to every edge')],
  ['text', T('Text: should be sharp in the middle and in all corners')],
];
let step = 0, away;
function paint() {
  if (colours.hidden) return;
  const canvas = colours.firstElementChild, pen = canvas.getContext('2d'), [kind] = steps[step];
  const w = canvas.width = Math.round(colours.clientWidth * devicePixelRatio), h = canvas.height = Math.round(colours.clientHeight * devicePixelRatio);
  pen.fillStyle = kind[0] === '#' ? kind : kind === 'text' ? '#fff' : '#000';
  pen.fillRect(0, 0, w, h);
  if (kind === 'bands') ['#fff', '#f00', '#0f0', '#00f'].forEach((end, i) => {
    const shade = pen.createLinearGradient(0, 0, w, 0);
    shade.addColorStop(0, '#000');
    shade.addColorStop(1, end);
    pen.fillStyle = shade;
    pen.fillRect(0, Math.round(h * i / 4), w, Math.ceil(h / 4));
  });
  if (kind === 'grid') {
    pen.fillStyle = '#fff';
    for (let i = 0; i <= 32; i++) { pen.fillRect(Math.round(i / 32 * (w - 1)), 0, 1, h); pen.fillRect(0, Math.round(i / 32 * (h - 1)), w, 1); }
  }
  if (kind === 'text') {
    pen.fillStyle = '#000';
    const edge = 24 * devicePixelRatio, short = colours.clientWidth < 1000, words = short ? T('The quick brown fox 0123') : T('The quick brown fox jumps over the lazy dog 0123456789');
    for (const [side, x, y, down] of [['left', edge, edge, 1], ['right', w - edge, edge, 1], ['center', w / 2, h / 2, 1], ['left', edge, h - edge, -1], ['right', w - edge, h - edge, -1]]) {
      pen.textAlign = side;
      pen.textBaseline = down > 0 ? 'top' : 'bottom';
      [10, 13, 16].forEach((size, i) => { pen.font = `${size * devicePixelRatio}px "Segoe UI", sans-serif`; pen.fillText(words, x, y + down * i * edge); });
    }
  }
}
function go(to) {
  step = to;
  hint.textContent = steps[step][1];
  // The words go away by themselves, so that they do not hide a faulty pixel. This starts them again.
  hint.style.animation = 'none';
  void hint.offsetWidth;
  hint.style.animation = '';
  hint.hidden = false;
  clearTimeout(away);
  away = setTimeout(() => { hint.hidden = true; }, 4000);
  paint();
}
function close(done) {
  if (colours.hidden) return;
  colours.hidden = true;
  if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
  if (done) $('screen-told').textContent = T('You saw all nine. Were they clean?');
  $('show').textContent = T('Show again');
  $('show').focus({ preventScroll: true });
}
const next = () => step + 1 < steps.length ? go(step + 1) : close(true);
$('show').addEventListener('click', () => {
  colours.hidden = false;
  // Where a browser has no full screen, the colours still fill the whole window.
  colours.requestFullscreen?.().catch(() => {});
  colours.focus();
  go(0);
});
colours.addEventListener('click', next);
colours.addEventListener('keydown', event => {
  if (event.repeat) return;
  if ([' ', 'ArrowRight', 'Enter'].includes(event.key)) next();
  else if (event.key === 'ArrowLeft') go(Math.max(0, step - 1));
  else if (event.key === 'Escape') close();
  else if (event.key !== 'Tab') return;
  event.preventDefault();
});
document.addEventListener('fullscreenchange', () => { if (!document.fullscreenElement) close(); });
addEventListener('resize', paint);
tell();
})();
