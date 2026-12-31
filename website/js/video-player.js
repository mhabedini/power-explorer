// The film behind the player's buttons, and the time bar of the page.

const film = document.querySelector('.player video');
const pause = document.querySelector('.pause');
pause.type = 'button';
let wanted = !matchMedia('(prefers-reduced-motion: reduce)').matches;
let seen = false;

function follow() {
  if (wanted && seen) film.play().catch(() => {}); else film.pause();
  pause.classList.toggle('still', !wanted);
  pause.setAttribute('aria-label', wanted ? T('Pause the film') : T('Play the film'));
  pause.innerHTML = `<svg viewBox="0 0 10 10" fill="#0b0b12"><path d="${wanted ? 'M1.6.6h2.2v8.8H1.6zM6.2.6h2.2v8.8H6.2z' : 'M2.2.5v9L9.4 5z'}"/></svg>`;
}
pause.addEventListener('click', () => { wanted = !wanted; follow(); });
new IntersectionObserver(([one]) => { seen = one.isIntersecting; follow(); }).observe(film);

// The time bar: every part of the page is as long in it as on the page.
const bar = document.querySelector('.timeline');
const parts = [...document.querySelectorAll('[data-chapter]')].map(part => {
  const item = document.createElement('li');
  item.innerHTML = `<a href="#${part.id}"><i></i><span></span></a>`;
  const link = item.firstChild;
  link.lastChild.textContent = part.dataset.chapter;
  bar.querySelector('ol').append(item);
  return { part, item, link, line: link.firstChild };
});
let edges = [], now;

function measure() {
  const top = parts.map(p => p.part.getBoundingClientRect().top + scrollY);
  top[0] = 0;
  const end = parts.at(-1).part.getBoundingClientRect().bottom + scrollY;
  edges = [...top, end];
  parts.forEach((p, i) => p.item.style.setProperty('--long', Math.round(edges[i + 1] - edges[i])));
  move();
}
function move() {
  const at = scrollY + innerHeight * .45;
  const here = Math.max(0, parts.findLastIndex((_, i) => at >= edges[i]));
  parts.forEach((p, i) => p.line.style.setProperty('--at', Math.min(1, Math.max(0, (at - edges[i]) / (edges[i + 1] - edges[i]))).toFixed(4)));
  bar.classList.toggle('off', scrollY < 240 || at > edges.at(-1) + 200);
  if (here === now) return;
  now = here;
  bar.firstChild.textContent = parts[here].part.dataset.chapter;
  parts.forEach((p, i) => i === here ? p.link.setAttribute('aria-current', 'true') : p.link.removeAttribute('aria-current'));
}
addEventListener('scroll', move, { passive: true });
new ResizeObserver(measure).observe(document.body);
measure();
