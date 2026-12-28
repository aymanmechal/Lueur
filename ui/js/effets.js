// SPDX-License-Identifier: GPL-3.0-or-later
// Effets : la liste, et l'editeur JSON.
import { $, act, api, esc, fill, icon, on, toast } from './base.js';

const EXAMPLE = {
  name: 'mon-effet', vars: { color: 'ff6b45' }, base: 'black',
  steps: [{ ms: 1200, type: 'fill', color: '$color', ease: 'out' }, { ms: 150, type: 'solid', color: 'ffffff' }, { ms: 800, type: 'fade', color: '$color' }],
};
const list = $('#fx-list'), text = $('#fx-json'), name = $('#fx-name');
const show = (fx) => { text.value = JSON.stringify(fx, null, 2); name.value = fx.name || ''; error(''); };
const error = (message) => { $('#fx-error').textContent = message; $('#fx-error').hidden = !message; text.classList.toggle('bad', !!message); };

export async function enter() {
  try {
    const { effects } = await api('/effects');
    fill(list, effects.map((f) => `<div class="row" data-name="${esc(f.name)}"><div><b>${esc(f.label)}</b><span>${esc(f.description || f.name)}</span></div>
      ${f.vars.color ? `<input type="color" value="#${esc(String(f.vars.color).replace('#', ''))}" aria-label="Couleur de ${esc(f.label)}">` : ''}
      <button class="btn quiet" data-do="edit">Modifier</button><button class="btn soft" data-do="play">${icon('play')}Lancer</button></div>`).join('')
      || `<div class="empty">${icon('magic-wand')}<b>Aucun effet</b>Écris un effet à droite, puis enregistre-le.</div>`);
  } catch (e) { toast(e.message, true); }
}

on(list, 'click', async (e) => {
  const b = e.target.closest('[data-do]'), row = e.target.closest('.row');
  if (!b) return;
  const fx = row.dataset.name, color = $('input', row)?.value.slice(1);
  if (b.dataset.do === 'play') act('/play', { name: fx, vars: color ? { color } : {} });
  else show(await api(`/effects/get?name=${encodeURIComponent(fx)}`));
});
on($('#fx-stop'), 'click', () => act('/stop'));

/** Envoie l'effet de l'editeur. */
async function send(path, extra = {}) {
  let fx;
  try { fx = { ...JSON.parse(text.value), ...extra }; } catch (e) { error(`Le JSON est mal écrit : ${e.message}`); return false; }
  try { await api(path, fx); error(''); return true; } catch (e) { error(e.message); return false; }
}
on($('#fx-play'), 'click', () => send('/play'));
on($('#fx-save'), 'click', async () => {
  const n = name.value.trim();
  name.classList.toggle('bad', !n);
  if (!n) return name.focus();
  if (await send('/effects/save', { name: n })) { toast('Effet enregistré.'); enter(); }
});
show(EXAMPLE);
