// SPDX-License-Identifier: GPL-3.0-or-later
// Ambiance : apercu en direct, luminosite, profil, couleur, ecran source.
import { $, act, api, check, choose, debounce, desk, esc, fill, icon, ledColor, loadDesk, nameOf, on, onStatus, press, rgb, screenName, setRange, store, strips, toast } from './base.js';

const PROFILES = [
  ['leger', 'leaf', 'Léger', 'Doux et discret, pour jouer'],
  ['equilibre', 'gauge', 'Équilibré', 'Fluide, pour tous les jours'],
  ['cine', 'film-slate', 'Ciné', 'Vif et immédiat, pour les vidéos'],
];
const pct = (v) => `${Math.round(v * 100)} %`;
const SLIDERS = [
  ['saturation', 'Couleurs', 'Plus haut, plus vif', 1, 3, .05, pct],
  ['smoothing', 'Douceur', 'Plus haut, plus lent', 0, .9, .01, pct],
  ['gamma', 'Contraste', 'Plus haut, plus de noirs', 1.4, 3, .05, (v) => v.toFixed(2).replace('.', ',')],
  ['depth', 'Zone lue', 'Largeur du bord de l\'écran', .04, .3, .01, pct],
  ['black_threshold', 'Seuil du noir', 'En dessous, les LED s\'éteignent', 0, 40, 1, (v) => v],
  ['fps', 'Images par seconde', 'Plus haut, plus fluide', 10, 60, 1, (v) => v],
];
const COLORS = ['ffffff', 'ffd9a8', 'ff6b45', 'ff0000', 'ff6a00', 'ffb000', 'ffd000', '00ff40', '00e5ff', '0050ff', '9b30ff', 'ff2a8a'];

// ---------- commandes ----------
choose($('#mode'), (v) => act('/mode', { name: v }));
choose($('#profiles'), (v) => act('/profile', { name: v }));
choose($('#crop'), (v) => act('/source', { name: v }));
choose($('#desk'), (v) => act('/screen', { id: v }));
on($('#auto'), 'click', () => act('/auto', { on: !store.status.auto_cine }));
on($('#reset'), 'click', () => act('/reset_profile', { name: store.status.profile }, 'Réglages d\'origine remis.'));

const sendBright = debounce((v) => act('/brightness', { v }), 60);
on($('#bright'), 'input', (e) => { setRange(e.target); $('#bright-o').textContent = `${e.target.value} %`; sendBright(+e.target.value); });

fill($('#sliders'), SLIDERS.map(([k, label, help, min, max, step]) => `<div class="slider" title="${help}"><label for="s-${k}">${label}</label><output class="num"></output>
  <input type="range" id="s-${k}" data-k="${k}" min="${min}" max="${max}" step="${step}"></div>`).join(''));
const sendSlider = debounce((k, v) => act('/set', { profile: store.status.profile, [k]: v }), 80);
on($('#sliders'), 'input', (e) => { drawSlider(e.target); sendSlider(e.target.dataset.k, +e.target.value); });
function drawSlider(input, value) {
  setRange(input, value);
  input.previousElementSibling.textContent = SLIDERS.find((s) => s[0] === input.dataset.k)[6](+input.value);
}

const swatch = (c) => `<button class="sw" type="button" data-v="${c}" style="background:#${c}" aria-label="Couleur #${c}"></button>`;
fill($('#swatches'), COLORS.map(swatch).join(''));
const setColor = (hex) => act('/color', { hex });
choose($('#swatches'), setColor);
choose($('#favs'), setColor);
on($('#pick'), 'input', debounce((e) => setColor(e.target.value.slice(1)), 60));
on($('#hex-form'), 'submit', (e) => {
  e.preventDefault();
  const v = $('#hex').value.trim().replace('#', ''), ok = /^[0-9a-f]{6}$/i.test(v);
  $('#hex').classList.toggle('bad', !ok);
  $('#hex-error').hidden = ok;
  if (ok) setColor(v);
});
on($('#fav'), 'click', () => {
  const c = store.status.static_color, known = store.status.favorite_colors.includes(c);
  act('/favorites', { [known ? 'remove' : 'add']: c });
});

// ---------- affichage ----------
let wasMissing = null;
onStatus((s) => {
  const screen = s.mode === 'ambilight', off = s.mode === 'off';
  press($('#mode'), s.mode);
  $('#profiles-tile').hidden = $('#source-tile').hidden = $('#fine-tile').hidden = !screen;
  $('#color-tile').hidden = screen || off;
  $('.bright').hidden = off;
  $('#stage').classList.toggle('c12', off);

  setRange($('#bright'), s.brightness);
  $('#bright-o').textContent = `${$('#bright').value} %`;

  fill($('#profiles'), PROFILES.map(([id, ic, name, text]) =>
    `<button class="choice" role="radio" data-v="${id}" aria-checked="${s.profile === id}">${icon(ic)}<div><b>${name}</b><span>${text}</span></div></button>`).join(''));
  check($('#auto'), s.auto_cine);
  $('#auto-text').textContent = s.auto_cine && s.video_fullscreen ? `En cours : ${s.video_app}` : 'Quand une vidéo est en plein écran';

  $('#fine-title').textContent = `Profil ${PROFILES.find((p) => p[0] === s.profile)[2]}`;
  const values = { ...s.profiles[s.profile], black_threshold: s.black_threshold };
  for (const [k] of SLIDERS) drawSlider($(`#s-${k}`), values[k]);

  fill($('#favs'), s.favorite_colors.map(swatch).join(''));
  $('#fav-wrap').hidden = !s.favorite_colors.length;
  for (const b of document.querySelectorAll('#color-tile .sw')) b.setAttribute('aria-pressed', b.dataset.v === s.static_color);
  if (document.activeElement !== $('#hex')) $('#hex').value = `#${s.static_color.toUpperCase()}`;
  $('#pick').value = `#${s.static_color}`;
  fill($('#fav'), icon('star') + (s.favorite_colors.includes(s.static_color) ? 'Retirer des favoris' : 'Ajouter aux favoris'));

  drawDesk(s);
  press($('#crop'), s.source);
  $('#crop-tools').hidden = s.source !== 'tiktok';
  if (!drag) drawZone(s);
  if (wasMissing !== s.screen_missing) { wasMissing = s.screen_missing; loadDesk().catch(() => {}); }
});

/** Plan des ecrans, a l'echelle, avec le choix automatique a gauche. */
function drawDesk(s) {
  const box = $('#desk'), W = box.clientWidth, H = box.clientHeight, auto = 118;
  if (!W) return;
  const x0 = Math.min(...s.screens.map((x) => x.x)), y0 = Math.min(...s.screens.map((x) => x.y));
  const w = Math.max(...s.screens.map((x) => x.x + x.w)) - x0, h = Math.max(...s.screens.map((x) => x.y + x.h)) - y0;
  const k = Math.min((W - auto - 12) / w, H / h), left = auto + 12 + (W - auto - 12 - w * k) / 2, top = (H - h * k) / 2;
  const button = (id, name, text, style) => `<button role="radio" data-v="${esc(id)}" aria-checked="${s.screen === id}" style="${style}">${esc(name)}<span>${esc(text)}</span></button>`;
  fill(box, button('auto', 'Automatique', 'Le plus proche', `left:0;top:0;width:${auto}px;height:100%`) + s.screens.map((x) =>
    button(x.id, screenName(x), x.primary ? 'Principal' : `${x.w} × ${x.h}`,
      `left:${left + (x.x - x0) * k}px;top:${top + (x.y - y0) * k}px;width:${x.w * k - 4}px;height:${x.h * k}px`)).join(''));
  const chosen = s.screens.find((x) => x.id === s.screen);
  $('#source-text').textContent = s.screen_missing ? 'L\'écran choisi n\'est pas branché. En attendant, chaque appareil suit l\'écran le plus proche.'
    : chosen ? `Tous les appareils suivent ${screenName(chosen)}.` : 'Chaque appareil suit l\'écran où il est posé.';
}
on(window, 'resize', debounce(() => { if (store.status) drawDesk(store.status); }, 100));

// ---------- cadre de la video ----------
let drag = null;
function drawZone(s, z = s.tiktok_zone) {
  const el = $('#zone');
  el.hidden = s.source !== 'tiktok' || s.mode !== 'ambilight';
  Object.assign(el.style, { left: pct4(z[0]), top: pct4(z[1]), width: pct4(z[2] - z[0]), height: pct4(z[3] - z[1]) });
}
const pct4 = (v) => `${v * 100}%`;
on($('#zone'), 'pointerdown', (e) => {
  e.preventDefault();
  const el = $('#zone'), box = $('#screen').getBoundingClientRect(), corner = e.target.dataset.h, from = [...store.status.tiktok_zone];
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v)), MIN = .05;
  drag = from;
  el.classList.add('drag');
  el.setPointerCapture(e.pointerId);
  const move = (ev) => {
    const dx = (ev.clientX - e.clientX) / box.width, dy = (ev.clientY - e.clientY) / box.height, z = [...from];
    if (!corner) {
      const x = clamp(dx, -from[0], 1 - from[2]), y = clamp(dy, -from[1], 1 - from[3]);
      drag = [from[0] + x, from[1] + y, from[2] + x, from[3] + y];
    } else {
      if (corner.includes('w')) z[0] = clamp(from[0] + dx, 0, from[2] - MIN); else z[2] = clamp(from[2] + dx, from[0] + MIN, 1);
      if (corner.includes('n')) z[1] = clamp(from[1] + dy, 0, from[3] - MIN); else z[3] = clamp(from[3] + dy, from[1] + MIN, 1);
      drag = z;
    }
    drawZone(store.status, drag);
  };
  on(el, 'pointermove', move);
  el.addEventListener('pointerup', () => {
    el.removeEventListener('pointermove', move);
    el.classList.remove('drag');
    const zone = drag;
    drag = null;
    act('/tiktok/zone', { zone });
  }, { once: true });
});
on($('#center'), 'click', () => {
  const c = $('#shot'), w = (9 / 16) / (c.width / c.height || 16 / 9);
  act('/tiktok/zone', { zone: [(1 - w) / 2, 0, (1 + w) / 2, 1] });
});
on($('#detect'), 'click', (e) => {
  const b = e.currentTarget;
  b.disabled = true;
  toast('Affiche ta vidéo en grand. Détection dans 5 secondes.');
  setTimeout(() => { b.disabled = false; act('/tiktok/detect', {}, 'Vidéo trouvée, cadre réglé.'); }, 5000);
});

// ---------- apercu ----------
let shotId = -1, shotAt = 0;
async function drawShot() {
  if (Date.now() - shotAt < 160) return;
  shotAt = Date.now();
  const r = await fetch('/capture/image', { method: 'POST', body: JSON.stringify({ since: shotId }) });
  if (r.status !== 200) return;
  const buf = await r.arrayBuffer(), v = new DataView(buf), w = v.getUint16(0, true), h = v.getUint16(2, true), px = new Uint8Array(buf, 8);
  shotId = v.getUint32(4, true);
  const c = $('#shot'), ctx = c.getContext('2d');
  if (c.width !== w || c.height !== h) { c.width = w; c.height = h; $('#screen').style.aspectRatio = `${w} / ${h}`; }
  const img = ctx.createImageData(w, h);
  for (let i = 0, j = 0; i < px.length; i += 3, j += 4) { img.data[j] = px[i]; img.data[j + 1] = px[i + 1]; img.data[j + 2] = px[i + 2]; img.data[j + 3] = 255; }
  ctx.putImageData(img, 0, 0);
}

function drawGlow(colors, linear) {
  const c = $('#glow'), ctx = c.getContext('2d'), W = c.clientWidth, H = c.clientHeight;
  if (c.width !== W || c.height !== H) { c.width = W; c.height = H; }
  ctx.fillStyle = '#17110E';
  ctx.fillRect(0, 0, W, H);
  const strip = strips()[0], screen = strip && desk.screens.find((s) => s.name === strip.place.screen);
  if (!screen) return;
  const el = $('#screen'), x0 = el.offsetLeft, y0 = el.offsetTop, w = el.offsetWidth, h = el.offsetHeight, R = w * .2;
  const leds = strip.leds.map(([x, y], i) => [x0 + ((x - screen.x) / screen.w) * w, y0 + ((y - screen.y) / screen.h) * h, ledColor(colors, strip.offset + i, linear)]);
  ctx.globalCompositeOperation = 'lighter';
  for (const [x, y, col] of leds) {
    const g = ctx.createRadialGradient(x, y, 0, x, y, R);
    g.addColorStop(0, rgb(col, .3));
    g.addColorStop(.4, rgb(col, .1));
    g.addColorStop(1, rgb(col, 0));
    ctx.fillStyle = g;
    ctx.fillRect(x - R, y - R, 2 * R, 2 * R);
  }
  ctx.globalCompositeOperation = 'source-over';
  for (const [x, y, col] of leds) {
    ctx.fillStyle = rgb(col.map((v) => Math.min(255, v * 1.25 + 24)));
    ctx.beginPath();
    ctx.arc(x, y, 3.2, 0, 7);
    ctx.fill();
  }
}

export async function live() {
  const s = store.status, screen = s.mode === 'ambilight';
  if (screen) await drawShot();
  $('#shot').hidden = !screen;
  const none = !strips().length;
  $('#stage-text').textContent = s.mode === 'off' ? 'Les LED sont éteintes.' : none ? 'Place une bande autour d\'un écran, dans Appareils, pour voir ses LED ici.' : '';
  const { colors } = await api('/preview');
  drawGlow(colors, screen);
  const others = desk.devices.filter((d) => d.n && d.connected && !(d.place?.kind === 'frame' && d.leds.length > 1));
  fill($('#chips'), others.map((d) => `<li><em></em>${esc(nameOf(d))}</li>`).join(''));
  document.querySelectorAll('#chips em').forEach((e, i) => { e.style.background = rgb(ledColor(colors, others[i].offset, screen)); });
}

export async function enter() {
  if (store.status) drawDesk(store.status);
  await loadDesk().catch((e) => toast(e.message, true));
}
