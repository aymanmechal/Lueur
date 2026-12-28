// SPDX-License-Identifier: GPL-3.0-or-later
// Ce qui sert a toutes les pages : requetes, icones, bulle, etat du moteur.
export const $ = (s, r = document) => r.querySelector(s);
export const $$ = (s, r = document) => [...r.querySelectorAll(s)];
export const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
export const icon = (name) => `<i data-i="${name}"></i>`;
export const on = (el, type, fn) => el.addEventListener(type, fn);

let ICONS = {};
export async function loadIcons() {
  ICONS = await (await fetch('/icons.json')).json();
}
export function paint(root = document) {
  for (const e of $$('i[data-i]:empty', root)) {
    const n = e.dataset.i, style = n.match(/-(bold|duotone)$/)?.[1] || 'regular';
    e.innerHTML = ICONS[`${style}/${n.replace(/-(bold|duotone)$/, '')}`] || '';
  }
}
/** Ecrit du HTML seulement s'il a change. Renvoie vrai s'il a fallu le faire. */
export function fill(el, html) {
  if (el.shown === html) return false;
  el.shown = html;
  el.innerHTML = html;
  paint(el);
  return true;
}

export async function api(path, body) {
  const r = await fetch(path, body === undefined ? {} : { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
    .catch(() => { throw new Error('Lueur ne répond pas.'); });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'Lueur ne répond pas.');
  return j;
}

let hide;
export function toast(text, bad = false) {
  const t = $('#toast');
  t.shown = null;
  fill(t, icon(bad ? 'warning' : 'check-circle') + `<span>${esc(text)}</span>`);
  t.classList.toggle('bad', bad);
  t.classList.remove('off');
  clearTimeout(hide);
  hide = setTimeout(() => t.classList.add('off'), 4000);
}

/** Etat du moteur (/status). Les pages s'y abonnent. */
export const store = { status: null };
const listeners = [];
export function onStatus(fn) { listeners.push(fn); }
export function setStatus(s) {
  store.status = s;
  for (const fn of listeners) fn(s);
}
/** Envoie une commande, affiche le nouvel etat, dit ce qui s'est passe. Renvoie la reponse, ou null si elle a echoue. */
export async function act(path, body = {}, done) {
  try {
    const r = await api(path, body);
    if (r.mode) setStatus(r);
    if (done) toast(done);
    return r;
  } catch (e) {
    toast(e.message, true);
    return null;
  }
}

export const debounce = (fn, ms) => { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; };
export const press = (group, value) => { for (const b of $$('button', group)) b.setAttribute('aria-pressed', b.dataset.v === value); };
export const check = (el, value) => el.setAttribute('aria-checked', !!value);
export const checked = (el) => el.getAttribute('aria-checked') === 'true';
export function setRange(input, value) {
  if (value !== undefined && document.activeElement !== input) input.value = value;
  input.style.setProperty('--p', `${((input.value - input.min) / (input.max - input.min)) * 100}%`);
}
/** Fait marcher les boutons d'un groupe a la souris et au clavier. */
export function choose(group, fn) {
  on(group, 'click', (e) => { const b = e.target.closest('[data-v]'); if (b) fn(b.dataset.v, b); });
}

export const TYPES = {
  mouse: ['mouse', 'Souris'], keyboard: ['keyboard', 'Clavier'], keypad: ['keyboard', 'Pavé'], gamepad: ['game-controller', 'Manette'],
  motherboard: ['cpu', 'Carte mère'], dram: ['memory', 'RAM'], gpu: ['graphics-card', 'Carte graphique'], cooler: ['fan', 'Ventilateur'],
  headset: ['headphones', 'Casque'], headset_stand: ['headphones', 'Support de casque'], ledstrip: ['lightbulb', 'Bande LED'],
  light: ['lightbulb', 'Ampoule'], case: ['desktop-tower', 'Boîtier'], speaker: ['speaker-high', 'Enceinte'],
  microphone: ['microphone', 'Micro'], mousemat: ['squares-four', 'Tapis de souris'],
};
export const typeOf = (d) => TYPES[d.type] || ['lightbulb', 'Appareil'];
export const nameOf = (d) => d.alias || d.name;
export const screenName = (s) => s.model || s.label;

/** Ecrans et appareils (/layout), partages entre les pages. */
export const desk = { screens: [], devices: [] };
export async function loadDesk() {
  Object.assign(desk, await api('/layout'));
  return desk;
}
/** Bandes autour d'un ecran, dont on connait la place des LED. */
export const strips = () => desk.devices.filter((d) => d.place?.kind === 'frame' && d.leds.length > 1);

/** Couleur d'une LED telle qu'on la voit : une LED est lineaire, un ecran ne l'est pas. */
const seen = Array.from({ length: 256 }, (_, i) => Math.round(255 * (i / 255) ** (1 / 2.2)));
export function ledColor(hex, i, linear = true) {
  const v = parseInt(hex.substr(i * 6, 6) || '0', 16), c = [v >> 16, (v >> 8) & 255, v & 255];
  return linear ? c.map((x) => seen[x]) : c;
}
export const rgb = (c, a = 1) => `rgb(${c[0]} ${c[1]} ${c[2]} / ${a})`;
