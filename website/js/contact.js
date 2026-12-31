// Contact: copies the address or the letter, and lets the letter in the picture fly.

const said = document.querySelector('.said'), flying = document.querySelector('.rocket');

async function copy(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* Older browsers, or not allowed. */ }
  const box = Object.assign(document.createElement('textarea'), { value: text, readOnly: true });
  box.style.cssText = 'position:fixed;opacity:0';
  document.body.append(box);
  box.select();
  const done = document.execCommand('copy');
  box.remove();
  return done;
}

function fly() {
  flying.classList.remove('off');
  flying.getBoundingClientRect();
  flying.classList.add('off');
}
flying.addEventListener('animationend', event => { if (event.animationName === 'trip') flying.classList.remove('off'); });

document.querySelectorAll('[data-copy]').forEach(button => {
  const name = button.textContent;
  let back;
  button.hidden = false;
  button.addEventListener('click', async () => {
    // The text of a letter is the one in the link beside it.
    const link = button.closest('.send')?.querySelector('a');
    const done = await copy(link ? new URL(link.href).searchParams.get('body') : button.dataset.copy);
    button.textContent = done ? T('Copied') : T('Not copied');
    said.textContent = done ? (link ? T('The text is copied.') : T('The address is copied.')) : T('Your browser did not allow it. Mark the text and copy it by hand.');
    if (done) fly();
    clearTimeout(back);
    back = setTimeout(() => { button.textContent = name; said.textContent = ''; }, 2200);
  });
});
document.querySelectorAll('a[href^="mailto:"]').forEach(link => link.addEventListener('click', fly));
