// A small player. Its tunes are not files: each is worked out while it plays, and only after somebody pressed play.

(() => {
const albums = [
  { name: 'Evening by the Sea', artist: 'The Lighthouse Trio, 2025', cover: 'evening-by-the-sea', beat: .34, root: 220, chords: [[0, 4, 7, 11], [-3, 0, 4, 7], [5, 9, 12, 16], [-5, -1, 2, 7]], sound: 'triangle',
    songs: [['Evening by the Sea', 247], ['Paper Boats', 201], ['Salt and Pine', 178], ['The Last Ferry', 312], ['Low Tide', 224], ['Harbour Lights', 266]] },
  { name: 'Winter Radio', artist: 'Mira Holt, 2024', cover: 'winter-radio', beat: .46, root: 196, chords: [[0, 3, 7, 10], [-4, 0, 3, 7], [3, 7, 10, 14], [-2, 2, 5, 10]], sound: 'sine',
    songs: [['Snow on the Line', 215], ['Green Sky', 243], ['Winter Radio', 198]] },
  { name: 'Ridge Songs', artist: 'Oak & Ember, 2026', cover: 'ridge-songs', beat: .25, root: 146.83, chords: [[0, 7, 12, 16], [5, 12, 17, 21], [-3, 4, 9, 12], [7, 11, 14, 19]], sound: 'sawtooth',
    songs: [['Long Way Up', 229], ['Copper Hill', 187]] },
];

const deck = document.getElementById('deck'), queue = document.getElementById('queue');
const [place, volume, much, song, left] = ['place', 'volume', 'much', 'song', 'left'].map(id => document.getElementById(id));
const clock = seconds => N(`${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`);
let album = 0, number = 0, at = 0, playing = false, shuffle = false, repeat = false, last = 0, timer;

// --- The sound ---

let audio, out, hall, step = 0, due = 0;
function start() {
  audio = new AudioContext();
  out = audio.createGain();
  const limit = audio.createDynamicsCompressor(), echo = audio.createDelay(1), again = audio.createGain();
  hall = audio.createGain();
  hall.gain.value = .3;
  echo.delayTime.value = .31;
  again.gain.value = .36;
  hall.connect(echo).connect(again).connect(echo).connect(out);
  out.connect(limit).connect(audio.destination);
  loud();
}
function loud() { if (out) out.gain.setTargetAtTime((volume.value / 100) ** 1.6 * .3, audio.currentTime, .02); }
function note(pitch, time, long, much, sound) {
  const tone = audio.createOscillator(), gain = audio.createGain(), dull = audio.createBiquadFilter();
  tone.type = sound;
  tone.frequency.value = pitch;
  dull.frequency.setValueAtTime(pitch * 7, time);
  dull.frequency.exponentialRampToValueAtTime(pitch * 1.6, time + long);
  gain.gain.setValueAtTime(0, time);
  gain.gain.linearRampToValueAtTime(much, time + .012);
  gain.gain.exponentialRampToValueAtTime(.0004, time + long);
  tone.connect(dull).connect(gain);
  gain.connect(out);
  gain.connect(hall);
  tone.start(time);
  tone.stop(time + long + .05);
}
/** Writes the notes of the next moments. Each song goes through the chords of its album in an order of its own. */
function write() {
  const { beat, root, chords, sound } = albums[album];
  // After a pause in the background, the notes that were missed are left out.
  if (due < audio.currentTime) due = audio.currentTime + .05;
  for (; due < audio.currentTime + 1.3; due += beat, step++) {
    const bar = Math.floor(step / 8), chord = chords[(bar * (1 + number % 2 * 2) + number) % 4], hit = step % 8;
    const pitch = half => root * 2 ** (half / 12) * 2 ** ((number % 3 - 1) / 12);
    if (!hit) { note(pitch(chord[0]) / 2, due, beat * 7, .5, 'sine'); for (const half of chord.slice(1)) note(pitch(half), due, beat * 8, .07, 'triangle'); }
    if ([0, 1, 2, 3, 5, 6][(hit + number) % 8] !== undefined) note(pitch(chord[(hit * 3 + bar + number) % 4]) * (hit % 3 ? 2 : 1), due + (hit % 2 ? beat * .06 : 0), beat * 3.2, sound === 'sawtooth' ? .14 : .26, sound);
    if (bar % 4 === 3 && hit === 6) note(pitch(chord[3]) * 2, due, beat * 5, .16, 'sine');
  }
}

// --- What is seen ---

const fill = input => input.style.setProperty('--at', `${(input.value - input.min) / (input.max - input.min) * 100}%`);
function tell() {
  const long = albums[album].songs[number][1];
  place.value = at;
  place.setAttribute('aria-valuetext', T('{} of {}', clock(at), clock(long)));
  left.textContent = T('{} of {}', clock(at), clock(long));
  fill(place);
}
function draw() {
  const { name, artist, cover, songs } = albums[album];
  document.body.dataset.album = album;
  for (const picture of deck.querySelectorAll('.record img')) picture.src = `${SITE}img/cover-${cover}.webp`;
  deck.querySelector('.cover').alt = T('Cover of the album {}', name);
  document.getElementById('album').textContent = name;
  document.getElementById('artist').textContent = artist;
  deck.querySelectorAll('[data-album]').forEach((button, i) => button.setAttribute('aria-pressed', i === album));
  queue.replaceChildren(...songs.map(([title, long], i) => {
    const row = document.createElement('li'), button = document.createElement('button');
    button.type = 'button';
    button.innerHTML = `${i === number ? '<i aria-hidden="true"><u></u><u></u><u></u></i>' : `<span>${N(i + 1)}</span>`}<span>${title}</span><span>${clock(long)}</span>`;
    if (i === number) button.setAttribute('aria-current', 'true');
    button.onclick = () => { const same = i === number; choose(album, i, !same || !playing); queue.children[i].firstChild.focus({ preventScroll: true }); };
    row.append(button);
    return row;
  }));
  song.textContent = songs[number][0];
  place.max = songs[number][1];
  tell();
}
function run(on) {
  playing = on;
  if (on && !audio) start();
  clearInterval(timer);
  if (on) {
    audio.resume();
    last = performance.now();
    due = 0;
    write();
    timer = setInterval(() => {
      const now = performance.now();
      at += (now - last) / 1000;
      last = now;
      if (at >= albums[album].songs[number][1]) return repeat ? (at = 0) : move(1);
      write();
      tell();
    }, 250);
  } else audio?.suspend();
  deck.classList.toggle('playing', on);
  deck.querySelector('.play').setAttribute('aria-label', on ? T('Pause') : T('Play'));
}
function choose(to, track, on = playing) {
  if (to !== album || track !== number) { [album, number, at, step] = [to, track, 0, 0]; }
  draw();
  run(on);
}
/** The next song or the one before, over the ends of the albums. */
function move(by) {
  const all = albums.flatMap((one, a) => one.songs.map((_, i) => [a, i]));
  const here = all.findIndex(([a, i]) => a === album && i === number);
  if (by < 0 && at > 3) { at = 0; return tell(); }
  const to = shuffle ? (here + 1 + Math.floor(Math.random() * (all.length - 1))) % all.length : (here + by + all.length) % all.length;
  choose(...all[to]);
}

const acts = {
  play: () => run(!playing),
  next: () => move(1),
  back: () => move(-1),
  shuffle: button => { shuffle = !shuffle; button.setAttribute('aria-pressed', shuffle); },
  repeat: button => { repeat = !repeat; button.setAttribute('aria-pressed', repeat); },
};
deck.addEventListener('click', event => {
  const button = event.target.closest('button');
  if (!button) return;
  if (button.dataset.do) acts[button.dataset.do](button);
  else if (button.dataset.album) choose(+button.dataset.album, +button.dataset.album === album ? number : 0);
});
place.addEventListener('input', () => { at = +place.value; tell(); });
volume.addEventListener('input', () => { much.textContent = T('{}%', volume.value); fill(volume); loud(); });
// The keys of the app, while one is at the player.
deck.addEventListener('keydown', event => {
  if (event.target.type === 'range' || event.ctrlKey || event.altKey) return;
  const long = albums[album].songs[number][1];
  if (event.key === ' ') run(!playing);
  else if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') { at = Math.min(long, Math.max(0, at + (event.key === 'ArrowLeft' ? -1 : 1) * (event.shiftKey ? 60 : 5))); tell(); }
  else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') { volume.value = +volume.value + (event.key === 'ArrowUp' ? 5 : -5); volume.dispatchEvent(new Event('input')); }
  else return;
  event.preventDefault();
});
draw();
fill(volume);
})();
