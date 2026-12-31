// The tabs that change a picture, and the rocket.

// The website, seen from any of its pages: the scripts lie in `js/` below it.
const SITE = new URL('..', document.currentScript.src).href;
// Texts of the scripts: in the other languages, texts.js beside the pages has them. `{}` stands for a value, `{0}` for the first one.
const { home: HOME = '', digits: DIGITS = '', marks: MARKS = '', texts: SAID = {} } = typeof TEXTS === 'undefined' ? {} : TEXTS;
/** A figure, with the digits and the signs of the language. */
const N = figure => String(figure).replace(/(\d)([.,])(?=\d)/g, (all, d, sign) => MARKS ? d + MARKS[+(sign === ',')] : all).replace(/\d/g, d => DIGITS[d] ?? d);
function T(text, ...values) {
  let at = 0;
  return (SAID[text] ?? text).replace(/\{(\d?)\}/g, (_, which) => { const value = values[which === '' ? at++ : which]; return typeof value === 'number' || /^[\d.,:%]+$/.test(value) ? N(value) : value; });
}
const file = name => `${SITE}img/${name}.webp`;

// Opened from a folder on the computer, an address that ends with / would only list its files.
const address = url => location.protocol === 'file:' ? url.replace(/\/(?=#|$)/, '/index.html') : url;
if (location.protocol === 'file:') document.addEventListener('click', event => { const link = event.target.closest('a[href]'); if (link) link.href = address(link.href); }, true);

// On a phone, the pictures of whole windows are larger than the screen, and a finger pushes them to the side.
const phone = matchMedia('(max-width: 760px)');
if (phone.matches) document.querySelectorAll('.frame .shot, .opens-shot .shot, .pair-shot, .together-shot').forEach(shot => {
  if (shot.getAttribute('width') < 1300 || shot.closest('.bag')) return;
  const pan = document.createElement('div');
  pan.className = 'pan';
  shot.replaceWith(pan);
  pan.append(shot);
});
/** Pushes a strip so far that one of its parts is in the middle. */
const middle = (strip, one) => {
  if (strip.scrollWidth <= strip.clientWidth) return;
  const a = strip.getBoundingClientRect(), b = one.getBoundingClientRect();
  strip.scrollBy({ left: b.left + b.width / 2 - a.left - a.width / 2, behavior: 'smooth' });
};

/** The words under a picture, and a link to the app's own page if it has one. */
function tell(words, { dataset }) {
  words.textContent = dataset.text;
  if (!dataset.page) return;
  const link = Object.assign(document.createElement('a'), { href: dataset.page, textContent: dataset.more });
  words.append(' ', link);
}

/** One set of tabs: buttons with `data-img`, and a panel with the picture they change. */
function tabs(root) {
  const buttons = [...root.querySelectorAll('[role="tab"]')];
  const panel = root.querySelector('[role="tabpanel"]');
  const shot = panel.querySelector('.shot');
  const words = panel.querySelector('.cap');
  const two = shot.hasAttribute('srcset');
  let turn = 0;

  const wide = () => two && window.innerWidth * window.devicePixelRatio > 1100;
  const fetchFirst = button => {
    const picture = new Image();
    picture.src = file(two && !wide() ? `${button.dataset.img}-960` : button.dataset.img);
    return picture.decode().catch(() => {});
  };

  async function choose(button, focus) {
    const mine = ++turn;
    for (const one of buttons) {
      const on = one === button;
      one.setAttribute('aria-selected', on);
      one.tabIndex = on ? 0 : -1;
    }
    if (focus) button.focus();
    middle(button.parentElement, button);
    panel.setAttribute('aria-labelledby', button.id);
    if (words) tell(words, button);
    shot.classList.add('swap');
    await fetchFirst(button);
    // Another one was chosen while this one was on its way.
    if (mine !== turn) return;
    const { img, alt, size } = button.dataset;
    if (size) {
      [shot.width, shot.height] = size.split('x').map(Number);
      shot.classList.toggle('little', shot.width < 500);
    }
    if (two) shot.srcset = `${file(`${img}-960`)} 960w, ${file(img)} 1920w`;
    shot.src = file(img);
    shot.alt = alt;
    if (shot.parentElement.className === 'pan') shot.parentElement.scrollLeft = 0;
    shot.classList.remove('swap');
  }

  buttons.forEach((button, at) => {
    button.type = 'button';
    button.tabIndex = button.getAttribute('aria-selected') === 'true' ? 0 : -1;
    if (at) button.setAttribute('aria-selected', button.getAttribute('aria-selected') ?? 'false');
    button.addEventListener('click', () => choose(button));
    button.addEventListener('pointerenter', () => fetchFirst(button), { once: true });
    button.addEventListener('keydown', event => {
      const back = document.dir === 'rtl' ? 'ArrowRight' : 'ArrowLeft';
      const on = document.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight';
      const to = { [on]: at + 1, ArrowDown: at + 1, [back]: at - 1, ArrowUp: at - 1, Home: 0, End: buttons.length - 1 }[event.key];
      if (to === undefined) return;
      event.preventDefault();
      choose(buttons[(to + buttons.length) % buttons.length], true);
    });
  });
}

document.querySelectorAll('[data-tabs]').forEach(tabs);

// The rocket takes off when the download starts.
const rocket = document.querySelector('.rocket');
if (rocket) {
  document.querySelectorAll('[data-launch]').forEach(link => link.addEventListener('click', () => rocket.classList.add('launch')));
  rocket.addEventListener('animationend', event => event.animationName === 'launch' && rocket.classList.remove('launch'));
}

// The film. Its colours light the page around it, and the apps beside it lead to their part. It is only loaded when somebody wants to see it.
const intro = document.getElementById('film');
if (intro) {
  const video = intro.querySelector('video'), play = intro.querySelector('.play'), light = intro.querySelector('canvas').getContext('2d');
  const scenes = [...intro.querySelectorAll('.scenes button')], starts = scenes.map(b => Number(b.dataset.at));
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  let wanted = false, seen = false, last = 0;

  video.controls = false;
  play.hidden = false;
  const start = () => video.play().catch(() => {}); // Without a click of the visitor, a browser may refuse a film with sound. The button is still there then.
  const from = at => {
    video.currentTime = at;
    start();
    video.scrollIntoView({ block: 'nearest' });
  };
  video.addEventListener('play', () => {
    const had = document.activeElement === play;
    play.hidden = true;
    video.controls = true;
    if (had) video.focus({ preventScroll: true });
  });
  intro.querySelector('.screen').addEventListener('click', () => play.hidden || start());
  scenes.forEach((button, i) => button.addEventListener('click', () => from(starts[i])));

  const shine = (picture, share) => { light.globalAlpha = share; light.drawImage(picture, 0, 0, 32, 18); };
  const poster = new Image();
  poster.onload = () => video.currentTime || shine(poster, 1);
  const show = () => {
    const t = video.currentTime;
    scenes.forEach((button, i) => {
      const end = starts[i + 1] ?? Number(button.dataset.to), on = t >= starts[i] && t < end;
      on ? button.setAttribute('aria-current', 'true') : button.removeAttribute('aria-current');
      button.style.setProperty('--seen', Math.min(1, Math.max(0, (t - starts[i]) / (end - starts[i]))));
    });
  };
  const tick = now => {
    if (now - last > 90) { last = now; show(); if (!calm) shine(video, .35); }
    if (!video.paused && !video.ended) requestAnimationFrame(tick);
  };
  video.addEventListener('playing', () => requestAnimationFrame(tick));
  video.addEventListener('seeked', () => { show(); shine(video, 1); });

  // The button at the top brings the visitor here, and the film starts when it can be seen. It rests when it is out of sight.
  document.querySelector('.watch').addEventListener('click', () => { wanted = true; if (seen) start(); });
  wanted = location.hash === '#film';
  new IntersectionObserver(([{ intersectionRatio: share }]) => {
    if (share > 0 && !poster.src) poster.src = video.poster;
    if (share > .5 && wanted) { wanted = false; start(); }
    if (share === 0 && seen) video.pause();
    seen = share > 0;
  }, { threshold: [0, .5, .6] }).observe(video);
}

// Past the yellow folder, the bar gets a line of its own for the tab to stand on.
const hero = document.querySelector('.hero');
if (hero) {
  new IntersectionObserver(([seen]) => document.querySelector('.bar').classList.toggle('away', seen.boundingClientRect.bottom < 420), { threshold: [0, .1, .2, .3, .4, .5] })
    .observe(hero);
}

// The menu of apps closes when one is chosen, so that it is not open when the visitor comes back.
const menu = document.getElementById('apps-menu');
menu?.addEventListener('click', event => event.target.closest('a') && menu.hidePopover?.());

// The flames and the crab rest while they are out of sight. The crab waits in its folder until most of it can be seen.
const crab = document.querySelector('.ferris');
const sight = new IntersectionObserver(all => all.forEach(({ target, isIntersecting, intersectionRatio }) => {
  if (!isIntersecting) target.classList.add('still');
  else if (target !== crab || intersectionRatio > .6) target.classList.remove('still');
}), { threshold: [0, .61] });
document.querySelectorAll('.rocket, .ferris, .mug').forEach(one => sight.observe(one));
// A click tells its story again: without any animation for a moment, all of them begin anew.
crab?.addEventListener('click', () => {
  crab.classList.add('anew');
  crab.getBoundingClientRect();
  crab.classList.remove('anew');
});
