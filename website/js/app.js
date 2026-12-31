// What the pages of all apps share.

// A key that is pressed goes down in the list, too. It does nothing else there.
const names = { ' ': 'Space', ArrowLeft: '←', ArrowRight: '→', ArrowUp: '↑', ArrowDown: '↓', Control: 'Ctrl', Delete: 'Del', Escape: 'Esc', PageUp: 'Page Up', PageDown: 'Page Down' };
const caps = [...document.querySelectorAll('.keys kbd')];
// Keys have other names on other keyboards.
for (const key of ['Space', 'Ctrl', 'Del', 'Esc', 'Page Up', 'Page Down', 'Enter', 'Shift']) names[key] = key;
const press = (event, down) => {
  const name = names[event.key] ?? (event.key.length === 1 ? event.key.toUpperCase() : event.key);
  for (const cap of caps) if (cap.textContent === name) cap.classList.toggle('down', down);
};
addEventListener('keydown', event => press(event, true));
addEventListener('keyup', event => press(event, false));
addEventListener('blur', () => caps.forEach(cap => cap.classList.remove('down')));
