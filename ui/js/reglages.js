// SPDX-License-Identifier: GPL-3.0-or-later
// Reglages : demarrage, extinction, theme, version, composants du PC, guide pour les IA.
import { $, $$, act, api, check, checked, choose, desk, esc, fill, icon, loadDesk, nameOf, on, onStatus, setStatus, store, toast } from './base.js';

const THEMES = [['auto', 'circle-half', 'Comme Windows'], ['aybar', 'circle-half', 'Comme AyBar'], ['light', 'sun', 'Clair'], ['dark', 'moon', 'Sombre']];

onStatus((s) => {
  for (const t of $$('[data-set]')) check(t, s[t.dataset.set]);
  $('#off-list').hidden = !s.power_off;
  fill($('#themes'), THEMES.map(([id, ic, name]) => `<button class="choice" role="radio" data-v="${id}" aria-checked="${s.theme === id}">${icon(ic)}<b>${name}</b></button>`).join(''));
  const u = s.update;
  $('#version').textContent = `Lueur ${s.version}`;
  $('#update-text').textContent = {
    uptodate: 'Tu as la dernière version.', available: `Lueur ${u.latest} est disponible.${u.can_install ? '' : ' Télécharge-la depuis le site.'}`, checking: 'Vérification…',
    downloading: `Téléchargement : ${u.progress} %`, installing: 'Installation. Lueur va redémarrer.', error: u.error,
  }[u.status] || '';
});

for (const t of $$('[data-set]')) on(t, 'click', () => act('/settings', { [t.dataset.set]: !checked(t) }));
choose($('#themes'), (v) => act('/theme', { name: v }));
on($('#update-check'), 'click', async (e) => {
  const b = e.currentTarget;
  b.classList.add('loading');
  try { setStatus({ ...store.status, update: await api('/update/check', {}) }); } catch (err) { toast(err.message, true); }
  b.classList.remove('loading');
});
on($('#pc'), 'click', async () => {
  const r = await act('/pc-components', {});
  if (r) toast(r.started ? 'Tes composants apparaîtront dans Appareils d\'ici une minute.' : 'Windows n\'a pas eu ton accord : rien n\'a changé.', !r.started);
});
on($('#copy-doc'), 'click', async () => {
  try { await navigator.clipboard.writeText(await (await fetch('/doc')).text()); toast('Guide copié. Colle-le à ton IA.'); } catch { toast('Impossible de copier. Ouvre 127.0.0.1:6743/doc dans ton navigateur.', true); }
});
on($('[data-open]'), 'click', () => act('/open-data', {}));
on($('#off-list'), 'click', async (e) => {
  const b = e.target.closest('.tog');
  if (!b) return;
  check(b, !checked(b));
  await act('/device/set', { key: b.dataset.key, off_with_pc: checked(b) });
});

export async function enter() {
  await loadDesk().catch(() => {});
  fill($('#off-list'), desk.devices.map((d) => `<div class="row"><div><b>${esc(nameOf(d))}</b></div><button class="tog" role="switch" data-key="${esc(d.key)}" aria-checked="${d.off_with_pc}" aria-label="Éteindre ${esc(nameOf(d))} avec le PC"></button></div>`).join(''));
}
