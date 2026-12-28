// SPDX-License-Identifier: GPL-3.0-or-later
// Notifications : quelle appli fait respirer les LED, et de quelle couleur.
import { $, act, api, check, esc, fill, icon, on, onStatus, store } from './base.js';

const list = $('#notif-list'), seen = $('#notif-seen');
let apps = [], labels = {};
/** Nom lisible : celui donne par AyBar, ou la fin de l'identifiant Windows. */
const label = (id) => labels[id] || id.split('!')[0].split('_')[0].split('.').pop() || id;

onStatus((s) => {
  const n = s.notifications;
  check($('#notif-on'), n.enabled);
  if (!list.contains(document.activeElement) || document.activeElement.tagName === 'BUTTON') {
    fill(list, Object.entries(n.apps).map(([id, r]) => `<div class="row" data-app="${esc(id)}"><div><b>${esc(r.label || id)}</b></div>
      <input type="color" value="#${esc(r.color)}" aria-label="Couleur pour ${esc(r.label)}">
      <select class="field" aria-label="Nombre de respirations">${[0, 1, 2, 3, 4, 5].map((t) => `<option value="${t}"${t === r.times ? ' selected' : ''}>${t ? `${t} fois` : 'Jamais'}</option>`).join('')}</select>
      <button class="btn soft" data-do="test">Tester</button><button class="btn quiet" data-do="remove" aria-label="Retirer ${esc(r.label)}">${icon('trash')}</button></div>`).join('')
      || `<div class="empty">${icon('bell')}<b>Aucune appli</b>Ajoute une appli à droite.</div>`);
  }
  drawSeen();
});
function drawSeen() {
  const known = store.status.notifications.apps, rest = apps.filter((a) => !known[a]);
  fill(seen, rest.map((a) => `<div class="row"><div><b title="${esc(a)}">${esc(label(a))}</b></div><button class="btn soft" data-add="${esc(a)}">${icon('plus')}Ajouter</button></div>`).join('')
    || '<p class="help">Une appli apparaît ici dès qu\'elle t\'envoie une notification.</p>');
}

on($('#notif-on'), 'click', () => act('/notif/enable', { on: !store.status.notifications.enabled }));
on(list, 'change', (e) => {
  const app = e.target.closest('.row').dataset.app;
  act('/notif/set', e.target.type === 'color' ? { app, color: e.target.value.slice(1) } : { app, times: +e.target.value });
});
on(list, 'click', (e) => {
  const b = e.target.closest('[data-do]');
  if (b) act(b.dataset.do === 'test' ? '/notif/test' : '/notif/remove', { app: b.closest('.row').dataset.app });
});
on(seen, 'click', (e) => { const b = e.target.closest('[data-add]'); if (b) act('/notif/set', { app: b.dataset.add, label: label(b.dataset.add) }); });

export async function enter() {
  ({ apps, labels } = await api('/notif/seen').catch(() => ({ apps: [], labels: {} })));
  drawSeen();
}
