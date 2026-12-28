// SPDX-License-Identifier: GPL-3.0-or-later
// Demarrage, navigation et ce qui est commun a toutes les pages.
import { $, $$, api, esc, fill, icon, loadIcons, onStatus, on, paint, setStatus, store, toast } from './base.js';
import * as ambiance from './ambiance.js';
import * as appareils from './appareils.js';
import * as effets from './effets.js';
import * as notifications from './notifications.js';
import * as reglages from './reglages.js';

const PAGES = { ambiance, appareils, effets, notifications, reglages };
let page = null;

function show() {
  const name = PAGES[location.hash.slice(1)] ? location.hash.slice(1) : 'ambiance';
  page = PAGES[name];
  for (const a of $$('.nav')) a.toggleAttribute('aria-current', a.hash === '#' + name);
  for (const v of $$('.view')) v.hidden = v.id !== 'v-' + name;
  $('#main').scrollTop = 0;
  page.enter?.();
}

onStatus((s) => {
  document.documentElement.dataset.theme = s.scheme;
  fill($('#state'), `<i class="dot${s.connected ? '' : ' off'}"></i><b>${s.connected ? `${s.devices} appareil${s.devices > 1 ? 's' : ''}` : esc(s.openrgb)}</b><span class="num">Processeur ${String(s.cpu).replace('.', ',')} %</span>`);

  $('#rivals').hidden = !s.rivals.length;
  fill($('#rivals'), `${icon('warning')}<span><b>${esc(s.rivals.join(', '))}</b> pilote les mêmes LED : elles peuvent clignoter. Ferme-le, ou coupe son éclairage.</span>`);

  const u = s.update, busy = ['downloading', 'installing'].includes(u.status);
  $('#update').hidden = !(u.can_install && (busy || u.status === 'available'));
  fill($('#update'), busy
    ? `${icon('download-simple')}<span>${u.status === 'installing' ? 'Installation. Lueur va redémarrer.' : `Téléchargement de Lueur ${esc(u.latest)}`}</span><div class="bar"><span style="width:${u.progress}%"></span></div>`
    : `${icon('arrow-circle-up')}<span>Lueur ${esc(u.latest)} est disponible.</span>${u.url ? `<a class="btn quiet" href="${esc(u.url)}" target="_blank" rel="noopener">Voir les nouveautés</a>` : ''}<button class="btn primary">Installer et redémarrer</button>`);
});
on($('#update'), 'click', async (e) => {
  if (!e.target.closest('button')) return;
  try { setStatus({ ...store.status, update: await api('/update/install', {}) }); } catch (err) { toast(err.message, true); }
});

let fails = 0;
async function poll() {
  if (document.hidden) return;
  try {
    setStatus(await api('/status'));
    fails = 0;
  } catch {
    if (++fails > 1) fill($('#state'), '<i class="dot off"></i><b>Lueur ne tourne pas</b><span></span>');
  }
}

await loadIcons();
paint();
await poll();
on(window, 'hashchange', show);
show();
setInterval(poll, 2000);
// apercu en direct : seulement pour la page affichee
let drawing = false;
setInterval(async () => {
  if (document.hidden || drawing || !page.live) return;
  drawing = true;
  try { await page.live(); } catch { /* le moteur redemarre : le prochain tour reessaie */ }
  drawing = false;
}, 66);
