// Typing caret card: the controls for ../ui/rice-caret.js. The caret keeps its own settings in this page's
// storage (riceCaret), so the browser-extension options store is left alone.
const rc = window.riceCaret;
const card = document.getElementById('stCaret');
if (card && !rc) card.hidden = true;

if (card && rc) {
  const HEX = /^#[0-9a-f]{6}$/;
  const $ = (id) => document.getElementById(id);
  const units = { width: ' px', gap: ' px', blinkMs: ' ms' };
  const controls = [...card.querySelectorAll('[data-rc]')];
  const key = (el) => el.dataset.rc;

  const paint = () => {
    const c = rc.get();
    for (const el of controls) {
      const k = key(el);
      if (el.type === 'checkbox') el.checked = c[k] !== false;
      else if (el.type === 'range') {
        el.value = c[k];
        $('rcv-' + k).textContent = c[k] + units[k];
      } else if (el.dataset.hexc) {
        if (document.activeElement !== el) el.value = c[k];
        $('rcs-' + k).style.background = c[k];
      }
    }
    for (const el of controls) {
      const k = key(el);
      if (k === 'top' || k === 'bottom') el.disabled = c.on === false;
      if (k === 'gradient' || k === 'blink' || k === 'width' || k === 'gap') el.disabled = c.on === false;
      if (k === 'blinkMs') el.disabled = c.on === false || c.blink === false;
    }
  };

  for (const el of controls) {
    const k = key(el);
    if (el.type === 'checkbox') {
      el.addEventListener('change', () => { rc.set({ [k]: el.checked }); paint(); });
    } else if (el.type === 'range') {
      el.addEventListener('input', () => { rc.set({ [k]: Number(el.value) }); paint(); });
    } else if (el.dataset.hexc) {
      const norm = () => el.value.trim().replace(/^([0-9a-f]{6})$/i, '#$1').toLowerCase();
      el.addEventListener('input', () => {
        const v = norm();
        el.classList.toggle('bad', Boolean(v) && !HEX.test(v));
        if (HEX.test(v)) { rc.set({ [k]: v }); $('rcs-' + k).style.background = v; }
      });
      el.addEventListener('blur', () => { el.classList.remove('bad'); paint(); });
    }
  }
  $('rcReset').addEventListener('click', () => { rc.reset(); paint(); });
  paint();
}
