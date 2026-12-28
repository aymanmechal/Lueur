// SPDX-License-Identifier: GPL-3.0-or-later
// Appareils : le plan du bureau, la liste, et les reglages de l'appareil choisi.
import { $, $$, act, api, check, checked, debounce, desk, esc, fill, icon, ledColor, loadDesk, nameOf, on, rgb, screenName, setRange, toast, typeOf } from './base.js';

const ROLES = [['sync', 'Suit l\'ambiance'], ['color', 'Garde sa couleur'], ['effects', 'Effets seulement'], ['off', 'Lueur n\'y touche pas']];
/** Ordre des cotes selon le sens du cable et le coin de la premiere LED. */
const ORDER = {
  cw: { BL: ['left', 'top', 'right', 'bottom'], TL: ['top', 'right', 'bottom', 'left'], TR: ['right', 'bottom', 'left', 'top'], BR: ['bottom', 'left', 'top', 'right'] },
  ccw: { BL: ['bottom', 'right', 'top', 'left'], BR: ['right', 'top', 'left', 'bottom'], TR: ['top', 'left', 'bottom', 'right'], TL: ['left', 'bottom', 'right', 'top'] },
};
const SIDES = { left: 'Gauche', top: 'Haut', right: 'Droite', bottom: 'Bas' };
const CORNERS = { BL: 'En bas à gauche', TL: 'En haut à gauche', TR: 'En haut à droite', BR: 'En bas à droite' };
/** Taille de depart sur le plan, en pixels du bureau. */
const SIZES = { mouse: [220, 400], keyboard: [1300, 450], keypad: [500, 450], gamepad: [560, 380], case: [700, 1500], headset: [600, 600], mousemat: [1600, 700], speaker: [400, 700], ledstrip: [1200, 120] };

let chosen = null, box = null, dragging = false;
const device = () => desk.devices.find((d) => d.key === chosen);

async function reload() {
  try { await loadDesk(); } catch (e) { toast(e.message, true); return; }
  if (!dragging) { drawPlan(); drawSide(); }
}
/** Enregistre un reglage de l'appareil choisi. */
async function save(body, done) {
  if (await act('/device/set', { key: chosen, ...body }, done)) await reload();
}
function select(key) {
  chosen = chosen === key ? null : key;
  $('#devices').shown = null;
  drawPlan();
  drawSide();
}

// ---------- plan ----------
const svg = $('#plan');
const el = (tag, attrs, parent, text) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const k in attrs) e.setAttribute(k, attrs[k]);
  if (text) e.textContent = text;
  return parent.appendChild(e);
};
function fit() {
  const xs = [], ys = [];
  const add = (x, y) => { xs.push(x); ys.push(y); };
  for (const s of desk.screens) { add(s.x, s.y); add(s.x + s.w, s.y + s.h); }
  for (const { place: p } of desk.devices) if (p?.kind === 'spot') { add(p.x, p.y); add(p.x + p.w, p.y + p.h); }
  if (!xs.length) add(0, 0), add(1920, 1080);
  const x = Math.min(...xs), y = Math.min(...ys), w = Math.max(...xs) - x, h = Math.max(...ys) - y, m = Math.max(w, h) * .08 + 60;
  box = [x - m, y - m, w + 2 * m, h + 2 * m + m * .6];
}
function drawPlan() {
  if (!box) fit();
  svg.replaceChildren();
  svg.setAttribute('viewBox', box.join(' '));
  const u = Math.max(box[2] / (svg.clientWidth || 700), box[3] / (svg.clientHeight || 440)); // un pixel a l'ecran
  for (const s of desk.screens) {
    el('rect', { x: s.x, y: s.y, width: s.w, height: s.h, rx: 12 * u, class: 'scr' }, svg);
    el('text', { x: s.x + s.w / 2, y: s.y + s.h / 2, 'text-anchor': 'middle', 'dominant-baseline': 'middle', class: 'scr-t', style: `font-size:${13 * u}px` }, svg, screenName(s));
  }
  const rank = {};
  for (const d of desk.devices) {
    const p = d.place;
    if (!p || !d.leds.length) continue;
    const g = el('g', { 'data-key': d.key, class: d.key === chosen ? 'sel' : '' }, svg);
    if (p.kind === 'frame') {
      const s = desk.screens.find((x) => x.name === p.screen) || desk.screens[0];
      if (!s) continue;
      const k = rank[s.name] = (rank[s.name] ?? -1) + 1; // plusieurs bandes : cote a cote, vers l'exterieur
      const pts = d.leds.map(([x, y]) => [x + Math.sign(Math.max(x - s.x - s.w, 0) || Math.min(x - s.x, 0)) * k * 8 * u, y + Math.sign(Math.max(y - s.y - s.h, 0) || Math.min(y - s.y, 0)) * k * 8 * u]);
      el('polyline', { points: pts.join(' '), class: 'strip' }, g);
      pts.forEach(([x, y], i) => el('circle', { cx: x, cy: y, r: 3 * u, class: 'led', 'data-led': d.offset + i }, g));
    } else {
      el('rect', { x: p.x, y: p.y, width: p.w, height: p.h, rx: 8 * u, class: 'spot' }, g);
      const gap = d.leds.length > 1 ? Math.hypot(d.leds[1][0] - d.leds[0][0], d.leds[1][1] - d.leds[0][1]) : Infinity;
      const r = Math.max(1.2 * u, Math.min(6 * u, Math.min(p.w, p.h) / 3, gap * .42));
      d.leds.forEach(([x, y], i) => el('circle', { cx: x, cy: y, r, class: 'led', 'data-led': d.offset + i }, g));
      el('text', { x: p.x + p.w / 2, y: p.y + p.h + 18 * u, 'text-anchor': 'middle', class: 'name', style: `font-size:${12 * u}px` }, g, nameOf(d));
      if (d.key === chosen) el('rect', { x: p.x + p.w - 7 * u, y: p.y + p.h - 7 * u, width: 14 * u, height: 14 * u, rx: 3 * u, class: 'grip' }, g);
    }
  }
}
const at = (e) => new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
/** Suit la souris jusqu'au relachement. `end` recoit vrai si elle a bouge. */
function track(e, move, end) {
  const from = at(e), inv = svg.getScreenCTM().inverse(), scale = inv.a;
  let moved = false;
  const mv = (ev) => {
    const dx = (ev.clientX - e.clientX) * scale, dy = (ev.clientY - e.clientY) * scale;
    moved ||= Math.hypot(ev.clientX - e.clientX, ev.clientY - e.clientY) > 4;
    if (moved) move(dx, dy, from);
  };
  const up = () => { removeEventListener('pointermove', mv); removeEventListener('pointerup', up); end(moved); };
  addEventListener('pointermove', mv);
  addEventListener('pointerup', up);
}
on(svg, 'pointerdown', (e) => {
  if (e.button) return;
  e.preventDefault();
  const g = e.target.closest('g[data-key]'), d = g && desk.devices.find((x) => x.key === g.dataset.key);
  if (!d || d.place.kind === 'frame') {
    const v = [...box];
    svg.classList.add('pan');
    track(e, (dx, dy) => { box = [v[0] - dx, v[1] - dy, v[2], v[3]]; svg.setAttribute('viewBox', box.join(' ')); },
      (moved) => { svg.classList.remove('pan'); if (!moved && d) select(d.key); });
    return;
  }
  const size = e.target.classList.contains('grip'), p = d.place, next = { ...p }, rect = $('.spot', g);
  dragging = true;
  track(e, (dx, dy) => {
    if (size) {
      next.w = Math.max(60, Math.round(p.w + dx));
      next.h = Math.max(40, Math.round(p.h + dy));
      rect.setAttribute('width', next.w);
      rect.setAttribute('height', next.h);
    } else {
      next.x = Math.round(p.x + dx);
      next.y = Math.round(p.y + dy);
      g.setAttribute('transform', `translate(${dx} ${dy})`);
    }
  }, async (moved) => {
    dragging = false;
    if (!moved) return select(d.key);
    await act('/device/set', { key: d.key, place: next });
    await reload();
  });
});
on(svg, 'wheel', (e) => {
  e.preventDefault();
  const p = at(e), k = e.deltaY > 0 ? 1.12 : 1 / 1.12;
  box = [p.x - (p.x - box[0]) * k, p.y - (p.y - box[1]) * k, box[2] * k, box[3] * k];
  drawPlan();
});
on($('#fit'), 'click', () => { fit(); drawPlan(); });

// ---------- colonne de droite ----------
function state(d) {
  if (!d.connected) return d.vendor === 'WiZ' ? 'Ne répond pas' : 'Pas trouvé';
  if (d.locked) return 'Refuse les commandes';
  if (!d.on) return 'Éteint';
  if (d.hours) return d.dark_now ? `Éteint jusqu'à ${d.hours.from}` : `Allumé jusqu'à ${d.hours.to}`;
  return d.role === 'sync' && !d.place ? 'Pas placé sur le plan' : ROLES.find((r) => r[0] === d.role)[1];
}
const toggle = (id, label, value) => `<button class="tog" role="switch" id="${id}" aria-label="${esc(label)}" aria-checked="${!!value}"></button>`;

function drawSide() {
  const side = $('#devices'), d = device();
  if (d) return drawDevice(side, d);
  const list = desk.devices;
  const lit = list.some((x) => x.on);
  fill(side, !list.length
    ? `<div class="empty">${icon('plugs-connected-duotone')}<b>Aucun appareil trouvé</b>Branche tes appareils, puis clique sur Rechercher.</div>`
    : `<h2>${list.length} appareil${list.length > 1 ? 's' : ''}<button class="btn quiet" id="all">${icon('power')}${lit ? 'Tout éteindre' : 'Tout allumer'}</button></h2><div class="rows">${list.map((x) => `
      <div class="row dev${x.connected ? '' : ' gone'}" tabindex="0" role="button" data-key="${esc(x.key)}">
        <span class="ico">${icon(typeOf(x)[0])}${x.connected && x.n ? `<em data-led="${x.offset}"></em>` : ''}</span>
        <div><b>${esc(nameOf(x))}</b><span>${typeOf(x)[1]} · ${esc(state(x))}</span></div>
        <button class="tog" role="switch" data-on="${esc(x.key)}" aria-checked="${x.on}" aria-label="Allumer ${esc(nameOf(x))}"></button>
      </div>`).join('')}</div>`);
}

/** Lignes de reglage : titre, commande, aide. */
const kv = (title, control, help = '', wide = false) => `<div class="kv"><b>${title}</b>${wide ? '' : control}${help ? `<small>${help}</small>` : ''}${wide ? `<div class="wide">${control}</div>` : ''}</div>`;
const slider = (id, title, min, max, step, value, text, help) =>
  `<div class="kv"><label for="${id}">${title}</label><output class="num">${text}</output><input class="wide" type="range" id="${id}" min="${min}" max="${max}" step="${step}" value="${value}">${help ? `<small>${help}</small>` : ''}</div>`;
const options = (list, value) => list.map(([v, t]) => `<option value="${esc(v)}"${String(v) === String(value) ? ' selected' : ''}>${esc(t)}</option>`).join('');
const select1 = (id, list, value) => `<select class="field" id="${id}">${options(list, value)}</select>`;
const warmText = (d, v) => {
  if (d.vendor === 'WiZ') return `${Math.round((6500 - 38 * Math.max(0, v)) / 50) * 50} K`;
  return !+v ? 'Neutre' : v > 0 ? `Plus chaud (${v})` : `Plus froid (${-v})`;
};

function frame(place) {
  const dir = place.dir === 'ccw' ? 'ccw' : 'cw', first = place.segments[0]?.[0] || 'left';
  const corner = Object.keys(CORNERS).find((c) => ORDER[dir][c][0] === first) || 'BL';
  return { dir, corner, count: { left: 0, top: 0, right: 0, bottom: 0, ...Object.fromEntries(place.segments) } };
}

function drawDevice(side, d) {
  const p = d.place, kind = p?.kind || 'none', wiz = d.vendor === 'WiZ';
  const head = `<h2><span class="line"><button class="btn quiet back" id="back">${icon('caret-right')}Appareils</button></span>${toggle('d-on', 'Allumer l\'appareil', d.on)}</h2>
    <div class="line"><input class="field grow" id="d-name" maxlength="40" placeholder="${esc(d.name)}" value="${esc(d.alias)}" aria-label="Nom">${d.connected ? `<button class="btn soft" id="d-find">${icon('eye')}Identifier</button>` : ''}</div>`;
  if (!d.connected) {
    fill(side, `${head}<p>${wiz ? 'L\'ampoule ne répond pas. Vérifie qu\'elle est allumée à l\'interrupteur, sur la même box que le PC. Lueur la reprend dès qu\'elle répond.'
      : 'OpenRGB ne trouve pas cet appareil. Vérifie qu\'il est branché ou allumé, puis clique sur Rechercher. Ses réglages sont gardés.'}</p>
      <div class="line foot"><button class="btn quiet danger" id="d-remove">${icon('trash')}${wiz ? 'Retirer l\'ampoule' : 'Oublier cet appareil'}</button></div>`);
    return;
  }
  let place = '';
  if (kind === 'frame') {
    const f = frame(p), total = Object.values(f.count).reduce((a, b) => a + b);
    place = kv('Écran', select1('f-screen', desk.screens.map((s) => [s.name, screenName(s)]), p.screen))
      + kv('Première LED', select1('f-corner', Object.entries(CORNERS), f.corner), 'Le coin où le câble arrive.')
      + kv('Sens', select1('f-dir', [['cw', 'Aiguilles d\'une montre'], ['ccw', 'Sens inverse']], f.dir))
      + kv(`LED par côté`, `<div class="sides">${ORDER[f.dir][f.corner].map((s) => `<label>${SIDES[s]}<input class="field num" type="number" min="0" max="${d.n}" data-side="${s}" value="${f.count[s]}"></label>`).join('')}</div>`, `${total} LED placées, l'appareil en annonce ${d.n}.`, true);
  } else if (kind === 'spot') {
    place = slider('p-spread', 'Zone d\'écran lue', .05, 1, .05, p.spread, `${Math.round(p.spread * 100)} %`, 'Part du bord d\'écran qu\'il suit.');
  }
  fill(side, `${head}
    ${d.locked ? '<p class="error">L\'ampoule refuse les commandes de Lueur. Dans l\'appli WiZ, ouvre Paramètres, puis Sécurité, et active « Autoriser tous les contrôles ».</p>' : ''}
    <div class="rows">
    ${slider('d-bright', 'Luminosité', 0, 100, 1, d.brightness, `${d.brightness} %`)}
    ${kv('Rôle', select1('d-role', ROLES, d.role))}
    ${d.role === 'color' ? kv('Sa couleur', `<input type="color" id="d-color" value="#${esc(d.color)}" aria-label="Couleur de l'appareil">`) : ''}
    ${d.role === 'sync' ? kv('Réactivité', select1('d-speed', [['doux', 'Douce'], ['normal', 'Normale'], ['vif', 'Vive']], d.speed)) : ''}
    ${slider('d-warm', 'Teinte du blanc', wiz ? 0 : -100, 100, 5, d.warmth, warmText(d, d.warmth), wiz ? 'De lumière du jour à blanc chaud.' : 'Si son blanc tire sur le bleu ou le jaune. Les couleurs vives ne changent pas.')}
    ${kv('Voir son blanc', `<button class="btn soft" id="d-white">${icon('sun')}Afficher 4 secondes</button>`)}
    ${kv('Placement', select1('d-place', [['frame', 'Autour d\'un écran'], ['spot', 'Posé sur le plan'], ['none', 'Pas placé']], kind))}
    ${place}
    ${kv('Seulement à certaines heures', toggle('d-hours', 'Seulement à certaines heures', d.hours))}
    ${d.hours ? kv('Allumé', `<span class="line"><input type="time" class="field num" id="h-from" value="${esc(d.hours.from)}" aria-label="À partir de">à<input type="time" class="field num" id="h-to" value="${esc(d.hours.to)}" aria-label="Jusqu'à"></span>`) : ''}
    ${kv('Notifications même éteint', toggle('d-notif', 'S\'allumer pour les notifications quand il est éteint', d.notifs_when_off))}
    ${wiz ? kv('Ampoule WiZ', `<button class="btn quiet danger" id="d-remove">${icon('trash')}Retirer</button>`)
      : kv('Images par seconde', select1('d-fps', [['auto', d.max_fps_set ? 'Auto' : `Auto (${d.max_fps})`], [10, '10'], [20, '20'], [30, '30'], [60, '60']], d.max_fps_set ?? 'auto'), 'Moins, c\'est plus léger pour un appareil sans fil.')}
    </div>`);
  for (const r of $$('input[type=range]', side)) setRange(r);
}

/** Bande autour d'un ecran, d'apres les champs affiches. */
function readFrame(d) {
  const dir = $('#f-dir').value, corner = $('#f-corner').value, count = frame(d.place).count;
  for (const i of $$('[data-side]')) count[i.dataset.side] = Math.max(0, parseInt(i.value, 10) || 0);
  return { ...d.place, screen: $('#f-screen').value, dir, segments: ORDER[dir][corner].map((s) => [s, count[s]]) };
}
function spot(d) {
  const s = desk.screens.find((x) => x.primary) || { x: 0, y: 0, w: 1920, h: 1080 }, [w, h] = SIZES[d.type] || [400, 300];
  const [x, y] = { mouse: [.78, 1.12], keyboard: [.5 - w / s.w / 2, 1.1], case: [1.08, 1 - h * .55 / s.h], gamepad: [.1, 1.12] }[d.type] || [.5 - w / s.w / 2, 1.15];
  return { kind: 'spot', x: Math.round(s.x + s.w * x), y: Math.round(s.y + s.h * y), w, h, spread: .25 };
}

const CHANGE = {
  'd-name': (v) => save({ alias: v.trim() }),
  'd-role': (v) => save({ role: v }),
  'd-color': (v) => save({ color: v.slice(1) }),
  'd-speed': (v) => save({ speed: v }),
  'd-fps': (v) => save({ max_fps: v }).then(() => setTimeout(reload, 300)),
  'd-place': (v, d) => save({ place: v === 'none' ? null : v === 'frame' ? 'auto-frame' : spot(d) }, v === 'spot' ? 'Glisse-le à sa place sur le plan.' : undefined),
};
const live1 = {
  'd-bright': [(v) => `${v} %`, debounce((key, v) => act('/device/set', { key, brightness: v }), 80)],
  'd-warm': [(v, d) => warmText(d, v), debounce((key, v) => act('/device/set', { key, warmth: v }), 80)],
  'p-spread': [(v) => `${Math.round(v * 100)} %`, debounce((key, v, d) => act('/device/set', { key, place: { ...d.place, spread: v } }), 80)],
};
const side = $('#devices');
on(side, 'input', (e) => {
  const [text, send] = live1[e.target.id] || [], d = device();
  if (!text) return;
  setRange(e.target);
  $('output', e.target.parentElement).textContent = text(+e.target.value, d);
  send(d.key, +e.target.value, d);
});
on(side, 'change', (e) => {
  const d = device(), t = e.target;
  if (CHANGE[t.id]) CHANGE[t.id](t.value, d);
  else if (live1[t.id]) setTimeout(reload, 200);
  else if (t.id.startsWith('h-') && $('#h-from').value && $('#h-to').value) save({ hours: { from: $('#h-from').value, to: $('#h-to').value } });
  else if (t.id.startsWith('f-') || t.dataset.side) save({ place: readFrame(d) });
});
on(side, 'click', async (e) => {
  const b = e.target.closest('button'), row = e.target.closest('.dev'), d = device();
  if (b?.dataset.on) {
    check(b, !checked(b));
    if (await act('/device/set', { key: b.dataset.on, on: checked(b) })) await reload();
  } else if (b?.id === 'all') {
    if (await act('/devices/all', { on: !desk.devices.some((x) => x.on) })) await reload();
  } else if (row) select(row.dataset.key);
  else if (b?.id === 'back') select(chosen);
  else if (b?.id === 'd-on') save({ on: !d.on });
  else if (b?.id === 'd-notif') save({ notifs_when_off: !d.notifs_when_off });
  else if (b?.id === 'd-hours') save({ hours: d.hours ? null : { from: '20:00', to: '07:00' } });
  else if (b?.id === 'd-find') act('/device/identify', { key: d.key });
  else if (b?.id === 'd-white') act('/device/identify', { key: d.key, white: true });
  else if (b?.id === 'd-remove') {
    chosen = null;
    if (await act(d.vendor === 'WiZ' ? '/wiz/remove' : '/device/forget', { key: d.key }, d.vendor === 'WiZ' ? 'Ampoule retirée.' : 'Appareil oublié.')) setTimeout(reload, 300);
  }
});
on(side, 'keydown', (e) => { if (e.target.classList.contains('dev') && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); select(e.target.dataset.key); } });

on($('#rescan'), 'click', async (e) => {
  const b = e.currentTarget;
  b.classList.add('loading');
  await act('/devices/rescan', {}, 'Recherche lancée. Ça prend une vingtaine de secondes.');
  setTimeout(() => { b.classList.remove('loading'); reload(); }, 22000);
});

// ---------- ampoules WiZ ----------
const wiz = $('#wiz'), found = $('#wiz-found');
on($('#wiz-open'), 'click', () => { fill(found, ''); wiz.showModal(); });
on($('#wiz-close'), 'click', () => wiz.close());
async function add(body, button) {
  button.classList.add('loading');
  try {
    const r = await api('/wiz/add', body);
    toast(r.locked ? r.message : 'Ampoule ajoutée. Elle suit maintenant ton ambiance.', r.locked);
    wiz.close();
    setTimeout(reload, 500);
  } catch (e) { fill(found, `<p class="error">${esc(e.message)}</p>`); }
  button.classList.remove('loading');
}
on($('#wiz-find'), 'click', async (e) => {
  const b = e.currentTarget;
  b.classList.add('loading');
  fill(found, '<p class="help">Recherche sur ton réseau…</p>');
  try {
    const { bulbs } = await api('/wiz/find', {});
    fill(found, bulbs.map((w) => `<div class="row"><span class="ico">${icon('lightbulb')}</span><div><b>Ampoule WiZ</b><span class="num">${esc(w.ip)}</span></div>${w.added ? '<span class="help">Déjà ajoutée</span>' : `<button class="btn soft" data-mac="${esc(w.mac)}" data-ip="${esc(w.ip)}">Ajouter</button>`}</div>`).join(''));
  } catch (err) { fill(found, `<p class="error">${esc(err.message)}</p>`); }
  b.classList.remove('loading');
});
on(found, 'click', (e) => { const b = e.target.closest('[data-mac]'); if (b) add({ mac: b.dataset.mac, ip: b.dataset.ip }, b); });
on($('#wiz-form'), 'submit', (e) => { e.preventDefault(); const ip = $('#wiz-ip').value.trim(); if (ip) add({ ip }, e.submitter); });

// ---------- direct ----------
let turns = 0, colors = '';
export async function live() {
  // un appareil peut apparaitre ou repondre a nouveau a tout moment
  if (++turns % 45 === 0 && !dragging && !side.contains(document.activeElement)) await reload();
  const p = await api('/preview');
  if (p.colors === colors && turns % 15) return;
  colors = p.colors;
  for (const c of $$('#plan [data-led]')) c.setAttribute('fill', rgb(ledColor(colors, +c.dataset.led)));
  for (const c of $$('#devices em[data-led]')) c.style.background = rgb(ledColor(colors, +c.dataset.led));
}
export async function enter() {
  await reload();
  fit();
  drawPlan();
}
