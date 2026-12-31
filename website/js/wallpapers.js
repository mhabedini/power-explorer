// The desktop at the top of the page. It begins with a picture that fits the hour.

(() => {
// The colour is that of the sky at the top; `pale` ones have dark words on them. Then the part to see on a narrow screen, and how thick the veil under the words is.
const pictures = [
  ['harbour-dawn', T('Harbour at dawn'), '#a9c6ee', true, 22],
  ['north-shore', T('North shore'), '#1466b3', false, 92],
  ['red-cabins', T('Red cabins'), '#1268b0', false, 14],
  ['fog-water', T('Fog on the water'), '#bccbd3', true, 60],
  ['autumn-ridge', T('Autumn ridge'), '#abc9e0', true, 80],
  ['last-ferry', T('The last ferry'), '#3b215f', false, 66, 62],
  ['lighthouse-dusk', T('Lighthouse at dusk'), '#39205f', false, 6, 66],
  ['aurora-bay', T('Aurora over the bay'), '#081434', false, 88, 42],
];
const layers = [...document.querySelectorAll('.wall img')];
const [title, why, mine, self, thumbs] = ['title', 'why', 'mine', 'self', 'thumbs'].map(id => document.getElementById(id));
const hour = new Date().getHours();
const own = hour < 5 ? 7 : hour < 9 ? 0 : hour < 13 ? 1 : hour < 16 ? 2 : hour < 18 ? 4 : hour < 20 ? 5 : hour < 22 ? 6 : 7;
let at = -1, turn = 0, timer;

async function set(number, reason) {
  const [name, words, colour, pale, see, veil = 88] = pictures[number], now = ++turn;
  at = number;
  [...thumbs.children].forEach((button, i) => button.setAttribute('aria-pressed', i === number));
  mine.hidden = number === own;
  title.textContent = words;
  why.textContent = reason;
  const [old, next] = layers[0].classList.contains('on') ? layers : [layers[1], layers[0]];
  next.src = `${SITE}img/photo-${name}${innerWidth * devicePixelRatio > 1100 ? '' : '-960'}.webp`;
  await next.decode().catch(() => {});
  next.style.setProperty('--see', `${see}%`);
  // Another one was chosen while this one was on its way.
  if (now !== turn) return;
  next.classList.add('on');
  old.classList.remove('on');
  document.body.style.setProperty('--tab', colour);
  document.body.style.setProperty('--veil', `${veil}%`);
  document.body.classList.toggle('pale', !!pale);
}
function stop() { clearInterval(timer); timer = undefined; self.setAttribute('aria-pressed', false); self.textContent = T('Change by itself'); }

thumbs.append(...pictures.map(([name, words], i) => {
  const button = document.createElement('button');
  button.type = 'button';
  button.innerHTML = `<img src="${SITE}img/photo-${name}-320.webp" width="320" height="200" alt="${words}">`;
  button.onclick = () => { stop(); set(i, T('Set as wallpaper of this page')); };
  return button;
}));
mine.addEventListener('click', () => { stop(); set(own, T('The one that you had before')); self.focus({ preventScroll: true }); });
self.addEventListener('click', () => {
  if (timer) return stop();
  const words = T('Here every 5 seconds. In the program every hour, 6 hours or day');
  self.setAttribute('aria-pressed', true);
  self.textContent = T('Stop');
  timer = setInterval(() => set((at + 1) % pictures.length, words), 5000);
  set((at + 1) % pictures.length, words);
});

set(own, T('It is {} now, and this one fits the hour', new Date().toLocaleTimeString(HOME ? document.documentElement.lang : [], { hour: 'numeric', minute: '2-digit' })));
})();
