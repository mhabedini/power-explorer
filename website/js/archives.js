// The bag at the top of the page. Its zip is a slider, so it can be pulled with the mouse, a finger or the arrow keys.

(() => {
const bag = document.getElementById('bag'), zip = document.getElementById('zip'), pull = document.getElementById('pull');
const [upper, lower] = ['upper', 'lower'].map(id => document.getElementById(id));
const smooth = (from, to, x) => { const t = Math.min(1, Math.max(0, (x - from) / (to - from))); return t * t * (3 - 2 * t); };

function draw() {
  const w = bag.clientWidth, h = bag.clientHeight, part = zip.value / 100;
  const shot = bag.querySelector('.shot'), middle = shot.offsetTop + shot.offsetHeight / 2;
  // The slider begins a little inside the page, and is out of sight when all is open.
  const at = 40 + part * (w + 60), away = smooth(.72, 1, part) * h * .3;
  // The two halves part behind the slider, like cloth that is held at the edge.
  // They stay inside the bag, so that no tooth is cut off at its edge.
  const most = { [-1]: middle - 26, 1: h - middle - 90 };
  const gap = (x, side) => x >= at ? 0 : most[side] * (1 - Math.exp(-((at - x) ** 1.25) * .125 * (1 + 700 / w) / most[side])) + away;
  const line = (side, off) => {
    let path = '';
    for (let x = -20; x <= w + 20; x += 20) path += `${path ? 'L' : 'M'}${x} ${(middle + side * (gap(x, side) + off)).toFixed(1)}`;
    return path;
  };
  for (const [half, side, edge] of [[upper, -1, -40], [lower, 1, h + 40]]) {
    const [cloth, seam, teeth] = half.children;
    cloth.setAttribute('d', `${line(side, 0)}L${w + 20} ${edge}L-20 ${edge}Z`);
    seam.setAttribute('d', line(side, 30));
    teeth.setAttribute('d', line(side, 3));
    half.style.opacity = 1 - smooth(.74, .94, part);
  }
  pull.setAttribute('transform', `translate(${at} ${middle})`);
  bag.style.setProperty('--middle', `${middle}px`);
  bag.classList.toggle('open', part === 1);
  zip.setAttribute('aria-valuetext', part === 1 ? T('Open') : part ? T('{}% open', Math.round(part * 100)) : T('Closed'));
}

let hand = false;
zip.addEventListener('input', () => { hand = true; draw(); });
zip.addEventListener('pointerdown', () => { hand = true; });
// Who lets go near the end wanted it open.
zip.addEventListener('change', () => { if (+zip.value > 78) glide(100); });
function glide(to, long = 700) {
  const from = +zip.value, begin = performance.now();
  hand = false;
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) { zip.value = to; return draw(); }
  requestAnimationFrame(function step(now) {
    if (hand) return;
    const t = Math.min(1, Math.max(0, (now - begin) / long));
    zip.value = from + (to - from) * (1 - (1 - t) ** 3);
    draw();
    if (t < 1) requestAnimationFrame(step);
  });
}
new ResizeObserver(draw).observe(bag);
draw();
// It opens a little by itself, so that one sees what it is.
new IntersectionObserver(([one], eye) => { if (one.isIntersecting) { eye.disconnect(); if (!hand) glide(38, 1500); } }, { threshold: .2 }).observe(bag);
})();
