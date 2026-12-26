'use strict';

const { invoke } = window.__TAURI__.core;
const { getCurrentWindow } = window.__TAURI__.window;
// Los eventos se emiten solo hacia esta WebView.
const listen = (name, fn) =>
  window.__TAURI__.event.listen(name, (e) => fn(e.payload), { target: { kind: 'Webview', label: 'main' } });

const $ = (id) => document.getElementById(id);
const appWindow = getCurrentWindow();

const HOME = 'vicbrow://nueva-pestaña';
const GMAIL = 'https://mail.google.com';
const MAX_RECENTS = 5;

const ENGINES = {
  google: ['Google', 'https://www.google.com/search?q='],
  duckduckgo: ['DuckDuckGo', 'https://duckduckgo.com/?q='],
  bing: ['Bing', 'https://www.bing.com/search?q='],
  brave: ['Brave Search', 'https://search.brave.com/search?q='],
  ecosia: ['Ecosia', 'https://www.ecosia.org/search?q='],
};

const DEFAULT_SITES = [
  { title: 'YouTube', url: 'https://www.youtube.com/', brand: 'youtube' },
  { title: 'Google', url: 'https://www.google.com/', brand: 'google' },
  { title: 'Wikipedia', url: 'https://es.wikipedia.org/', brand: 'wikipedia' },
  { title: 'GitHub', url: 'https://github.com/', brand: 'github' },
  { title: 'WhatsApp', url: 'https://web.whatsapp.com/', brand: 'whatsapp' },
];

// ------------------------------------------------------------ datos locales

function load(key, fallback) {
  try {
    return JSON.parse(localStorage.getItem(key)) ?? fallback;
  } catch {
    return fallback;
  }
}
const save = (key, value) => localStorage.setItem(key, JSON.stringify(value));

const settings = { engine: 'google', adblock: true, paused: [], suspendMinutes: -1, incognito: false, ...load('settings', {}) };
// Hasta la 0.1.2 el valor inicial era 5 minutos; ahora es automático.
if (!settings.autoSuspend) Object.assign(settings, { autoSuspend: true, suspendMinutes: settings.suspendMinutes === 5 ? -1 : settings.suspendMinutes });
if (!ENGINES[settings.engine]) settings.engine = 'google';
let recents = load('recents', []);

// ------------------------------------------------------------ pestañas

/** @type {{id:number,url:string,title:string,icon:string,loading:boolean,canBack:boolean,canForward:boolean,blocked:number,suspended:boolean,draft:string|null,el:HTMLElement}[]} */
const tabs = [];
let current = null;
let nextId = 1;

const isHome = (tab) => !tab.url;
const findTab = (id) => tabs.find((t) => t.id === id);

/** Convierte lo escrito en una URL: dirección si lo parece, búsqueda en otro caso. */
function resolve(input) {
  const text = input.trim();
  if (!text) return null;
  if (/^vicbrow:/i.test(text)) return '';
  if (/^(https?|file):\/\/\S+$/i.test(text)) return text;
  if (!/\s/.test(text)) {
    const host = text.split(/[/?#]/)[0];
    if (/^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?$/i.test(host)) return 'http://' + text;
    if (/^([\p{L}\d-]+\.)+\p{L}{2,}(:\d+)?$/iu.test(host)) return 'https://' + text;
  }
  return ENGINES[settings.engine][1] + encodeURIComponent(text);
}

function createTab({ id = nextId++, url = '', background = false, after = null, private: isPrivate = false } = {}) {
  const el = document.createElement('div');
  el.className = 'tab';
  el.setAttribute('role', 'tab');
  el.innerHTML = `<span class="favicon"></span><span class="title"></span><button class="close" title="Cerrar (Ctrl+W)" tabindex="-1">${ICONS.close}</button>`;
  const tab = { id, url, title: '', icon: '', loading: !!url, canBack: false, canForward: false, blocked: 0, suspended: false, draft: null, private: isPrivate, warning: null, el };
  el.classList.toggle('private', isPrivate);

  el.addEventListener('mousedown', (e) => {
    if (e.button === 0 && !e.target.closest('.close')) selectTab(tab);
    if (e.button === 1) e.preventDefault();
  });
  el.addEventListener('auxclick', (e) => e.button === 1 && closeTab(tab));
  el.querySelector('.close').addEventListener('click', () => closeTab(tab));

  const index = after ? tabs.indexOf(after) + 1 : tabs.length;
  $('tabs').insertBefore(el, tabs[index]?.el ?? null);
  tabs.splice(index, 0, tab);
  renderTab(tab);
  if (!background) selectTab(tab);
  return tab;
}

function newTab(isPrivate = settings.incognito) {
  createTab({ private: isPrivate });
  focusAddress();
}

function selectTab(tab) {
  if (tab === current) return;
  if (current) current.draft = document.activeElement === $('address') ? $('address').value : null;
  const previous = current;
  current = tab;
  if (previous) renderTab(previous);
  renderTab(tab);
  renderBars();
  tab.el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  invoke('activate', { id: tab.id });
  if (tab.suspended) {
    // Estaba liberada: se vuelve a cargar desde la URL guardada.
    tab.suspended = false;
    openUrl(tab, tab.url);
  }
}

function closeTab(tab) {
  const index = tabs.indexOf(tab);
  if (index < 0) return;
  if (tabs.length === 1) {
    appWindow.close();
    return;
  }
  tabs.splice(index, 1);
  tab.el.remove();
  if (tab === current) {
    current = null;
    selectTab(tabs[Math.min(index, tabs.length - 1)]);
  }
  dropAsks(tab.id);
  invoke('release', { id: tab.id });
}

function openUrl(tab, url) {
  tab.draft = null;
  tab.warning = null;
  if (!url) {
    goHome(tab);
    return;
  }
  tab.url = url;
  tab.loading = true;
  renderTab(tab);
  if (tab === current) renderBars();
  invoke('navigate', { id: tab.id, url, private: tab.private }).catch(() => {
    tab.loading = false;
    renderTab(tab);
  });
}

function goHome(tab) {
  Object.assign(tab, { url: '', title: '', icon: '', loading: false, canBack: false, canForward: false, blocked: 0, popup: null, direct: null, warning: null });
  dropAsks(tab.id);
  invoke('release', { id: tab.id });
  renderTab(tab);
  if (tab === current) renderBars();
}

function submit(input) {
  const url = resolve(input);
  if (url !== null) openUrl(current, url);
}

// ------------------------------------------------------------ dibujo

function iconFor(site) {
  if (site.icon) {
    const img = new Image();
    img.src = site.icon;
    img.alt = '';
    return img;
  }
  const holder = document.createElement('template');
  holder.innerHTML = BRAND_ICONS[site.brand] ?? ICONS.globe;
  return holder.content.firstChild;
}

function renderTab(tab) {
  const { el } = tab;
  const title = isHome(tab) ? (tab.private ? 'Incógnito' : 'Nueva pestaña') : tab.title || tab.url;
  el.classList.toggle('active', tab === current);
  el.classList.toggle('loading', tab.loading);
  el.classList.toggle('suspended', tab.suspended);
  el.setAttribute('aria-selected', tab === current);
  el.title = tab.suspended ? `${title} (suspendida para ahorrar memoria)` : title;
  el.querySelector('.title').textContent = title;
  const incognito = isHome(tab) && tab.private;
  const icon = incognito ? 'incognito' : isHome(tab) ? 'assets/logo.webp' : tab.icon;
  if (el.dataset.icon !== icon) {
    el.dataset.icon = icon;
    if (incognito) el.querySelector('.favicon').innerHTML = ICONS.incognito;
    else el.querySelector('.favicon').replaceChildren(iconFor({ icon }));
  }
}

function setIcon(el, name) {
  if (el.dataset.shown === name) return;
  el.dataset.shown = name;
  el.innerHTML = ICONS[name];
}

function displayUrl(url) {
  if (!url) return HOME;
  try {
    return decodeURI(url);
  } catch {
    return url;
  }
}

function renderBars(keepAddress = false) {
  if (!current) return;
  if (!keepAddress) $('address').value = current.draft ?? displayUrl(current.warning?.url ?? current.url);
  $('back').disabled = !current.canBack;
  $('forward').disabled = !current.canForward;
  setIcon($('reload'), current.loading ? 'stop' : 'reload');
  $('reload').title = current.loading ? 'Detener' : 'Recargar';
  renderShield();
  renderBlockedPopup();
  renderInfobar();
  renderWarning();
  $('private-note').hidden = !current.private;
  $('recents').hidden = current.private;
  document.body.classList.toggle('incognito', current.private);
  const home = $('home');
  const wasHidden = home.style.visibility === 'hidden';
  // La página web cubre esta zona; ocultarla evita dibujar lo que no se ve.
  home.style.visibility = isHome(current) ? '' : 'hidden';
  if (wasHidden && isHome(current)) $('search').value = '';
}

const hostOf = (url) => {
  try {
    return new URL(url).hostname;
  } catch {
    return '';
  }
};
/** Sitio pausado al que pertenece la página, si lo hay. */
const pausedBy = (url) => settings.paused.find((p) => hostOf(url) === p || hostOf(url).endsWith(`.${p}`));

function renderShield() {
  const count = current?.blocked ?? 0;
  const host = hostOf(current?.url);
  const on = settings.adblock && !pausedBy(current?.url);
  $('shield').classList.toggle('off', !on);
  $('shield').setAttribute('aria-pressed', on);
  $('shield-count').hidden = !on || !count;
  $('shield-count').textContent = count > 999 ? '999+' : count;
  const blocked = `${count} ${count === 1 ? 'elemento bloqueado' : 'elementos bloqueados'}`;
  if (!settings.adblock) $('shield').title = 'Protección desactivada en todos los sitios. Clic para activarla.';
  else if (!host) $('shield').title = 'Protección activada.';
  else if (on) $('shield').title = `${blocked} en esta página. Clic para pausar la protección en ${siteKey(current.url)}.`;
  else $('shield').title = `Protección en pausa en ${siteKey(current.url)}. Clic para activarla.`;
}

/** Aviso en la barra de direcciones: abrir lo bloqueado, o saltarse una página intermedia. */
function renderBlockedPopup() {
  const url = current?.popup ?? current?.direct;
  $('popup-blocked').hidden = !url;
  if (!url) return;
  const site = hostOf(url).replace(/^www\./, '');
  $('popup-blocked').textContent = current.popup ? `Bloqueado: ${site} · Abrir` : `Ir directo a ${site}`;
  $('popup-blocked').title = current.popup ? `La página intentó abrir ${url}` : `Destino del enlace: ${url}`;
}

$('popup-blocked').addEventListener('click', () => {
  const { popup, direct } = current;
  Object.assign(current, { popup: null, direct: null });
  if (popup) openUrl(createTab({ after: current, private: current.private }), popup);
  else openUrl(current, direct);
});

// ------------------------------------------------------------ permisos y descargas

const PERMISSIONS = {
  camera: 'usar la cámara',
  microphone: 'usar el micrófono',
  geolocation: 'conocer tu ubicación',
  notifications: 'enviarte notificaciones',
  clipboard: 'leer el portapapeles',
  sensors: 'usar los sensores del equipo',
  downloads: 'descargar varios archivos',
  files: 'modificar archivos de tu equipo',
  fonts: 'ver las fuentes instaladas',
  windows: 'controlar ventanas en tus pantallas',
  midi: 'usar dispositivos MIDI',
};
/** Lo que decidió el usuario: `https://sitio.com camera` -> sí o no. */
let permissions = load('permissions', {});
let asks = [];

const permissionKey = ({ url, kind }) => `${new URL(url).origin} ${kind}`;
/** Solo se recuerda en sitios con conexión segura y fuera del modo incógnito. */
const canRemember = ({ id, url }) => url.startsWith('https://') && !findTab(id)?.private;

listen('ask', (ask) => {
  if (ask.kind !== 'download' && canRemember(ask)) {
    const saved = permissions[permissionKey(ask)];
    if (saved !== undefined) {
      invoke('answer', { ask: ask.ask, allow: saved });
      return;
    }
  }
  asks.push(ask);
  renderInfobar();
});

/** Pregunta de la pestaña visible o del panel lateral. */
const currentAsk = () => asks.find((a) => a.id === current?.id || (a.id === SIDE && !$('ai-panel').hidden));

function renderInfobar() {
  const ask = currentAsk();
  const wasHidden = $('infobar').hidden;
  $('infobar').hidden = !ask;
  if (ask) {
    const from = hostOf(ask.url).replace(/^www\./, '') || 'un archivo local';
    const start = from.replace(/^un /, 'Un ');
    const download = ask.kind === 'download';
    $('infobar-text').textContent = !download
      ? `${start} quiere ${PERMISSIONS[ask.kind]}.`
      : ask.dangerous
        ? `«${ask.name}» puede dañar tu equipo. Guárdalo solo si confías en ${from}.`
        : `${start} ha empezado una descarga sin que la pidieras: «${ask.name}».`;
    $('infobar-yes').textContent = download ? 'Guardar' : 'Permitir';
    $('infobar-no').textContent = download ? 'Descartar' : 'Bloquear';
  }
  if (wasHidden !== !ask) syncLayout();
}

function answerAsk(allow) {
  const ask = currentAsk();
  if (!ask) return;
  asks = asks.filter((a) => a !== ask);
  invoke('answer', { ask: ask.ask, allow });
  if (ask.kind !== 'download' && canRemember(ask)) {
    permissions[permissionKey(ask)] = allow;
    save('permissions', permissions);
  }
  renderInfobar();
}
$('infobar-yes').addEventListener('click', () => answerAsk(true));
$('infobar-no').addEventListener('click', () => answerAsk(false));

/** La página que preguntaba ya no está. Una descarga sí puede seguir esperando. */
function dropAsks(id, permissionsOnly = false) {
  const gone = asks.filter((a) => a.id === id && !(permissionsOnly && a.kind === 'download'));
  if (!gone.length) return;
  asks = asks.filter((a) => !gone.includes(a));
  for (const { ask } of gone) invoke('answer', { ask, allow: false });
  renderInfobar();
}

$('clear-permissions').addEventListener('click', () => {
  permissions = {};
  save('permissions', permissions);
  $('permissions-status').textContent = 'Hecho. Los sitios volverán a preguntar.';
});

// ------------------------------------------------------------ avisos a página completa

const WARNINGS = {
  http: ['Conexión sin cifrar', 'Este sitio no ofrece una conexión segura (HTTPS). Otras personas en la red podrían ver o cambiar lo que envías y recibes.'],
  danger: ['Sitio peligroso', 'Está en una lista de páginas que distribuyen virus o se hacen pasar por otras para robar contraseñas.'],
};

function renderWarning() {
  const warning = current?.warning;
  $('warning').hidden = !warning;
  $('home').hidden = !!warning;
  if (!warning) return;
  [$('warning-title').textContent, $('warning-text').textContent] = WARNINGS[warning.kind];
  $('warning-url').textContent = warning.url;
}

listen('warning', ({ id, kind, url }) => {
  const tab = findTab(id);
  if (!tab) return;
  Object.assign(tab, { warning: { kind, url }, loading: false });
  renderTab(tab);
  if (tab === current) renderBars();
});

$('warning-back').addEventListener('click', async () => {
  const tab = current;
  tab.warning = null;
  if (await invoke('uncover', { id: tab.id })) {
    if (tab === current) renderBars();
  } else goHome(tab);
});
$('warning-go').addEventListener('click', async () => {
  const tab = current;
  const { kind, url } = tab.warning;
  await invoke('allow_site', { kind, url });
  openUrl(tab, url);
});

listen('upgrading', ({ id, url }) => setTimeout(() => invoke('https_timeout', { id, url }), 6000));

// ------------------------------------------------------------ recientes

const siteKey = (url) => {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
};

/** Guarda la última página visitada de cada sitio, para que uno solo no ocupe las 5 tarjetas. */
function remember(tab) {
  if (tab.private || !/^https?:/i.test(tab.url)) return;
  const key = siteKey(tab.url);
  recents = [
    { title: tab.title || key, url: tab.url, icon: tab.icon },
    ...recents.filter((r) => siteKey(r.url) !== key),
  ].slice(0, MAX_RECENTS);
  saveRecents();
}

function saveRecents() {
  save('recents', recents);
  renderRecents();
}

function renderRecents() {
  const used = new Set(recents.map((r) => siteKey(r.url)));
  const sites = [...recents, ...DEFAULT_SITES.filter((s) => !used.has(siteKey(s.url)))].slice(0, MAX_RECENTS);
  $('recents').replaceChildren(
    ...sites.map((site) => {
      const card = document.createElement('button');
      const label = document.createElement('span');
      const brand = DEFAULT_SITES.find((s) => siteKey(s.url) === siteKey(site.url))?.brand;
      card.className = 'card';
      card.title = `${site.title}\n${site.url}`;
      label.textContent = site.title;
      card.append(iconFor(brand ? { brand } : site), label);
      card.addEventListener('click', () => openUrl(current, site.url));
      card.addEventListener('auxclick', (e) => {
        if (e.button === 1) openUrl(createTab({ background: true, after: current, private: current.private }), site.url);
      });
      return card;
    }),
  );
}

// ------------------------------------------------------------ eventos de las páginas

listen('tab', (data) => {
  const tab = findTab(data.id);
  // Una pestaña en inicio o suspendida puede recibir eventos atrasados de la vista liberada.
  if (!tab || isHome(tab) || tab.suspended) return;
  const { id, visited, ...changes } = data;
  if (changes.url === 'about:blank') delete changes.url;
  const urlChanged = changes.url !== undefined && changes.url !== tab.url;
  if (changes.loading) {
    Object.assign(tab, { popup: null, direct: null });
    dropAsks(id, true);
  }
  if (urlChanged && siteKey(changes.url) !== siteKey(tab.url)) tab.icon = '';
  Object.assign(tab, changes);
  renderTab(tab);

  if (visited) {
    remember(tab);
    addVisit(tab);
  } else if (!tab.private && (changes.icon || changes.title)) {
    const entry = recents.find((r) => r.url === tab.url);
    if (entry && (entry.icon !== tab.icon || entry.title !== tab.title)) {
      entry.icon = tab.icon || entry.icon;
      entry.title = tab.title || entry.title;
      saveRecents();
    }
  }
  if (!visited) {
    if (urlChanged && !tab.loading) addVisitLater(tab);
    else if (changes.title) titleVisit(tab);
  }
  if (tab === current) renderBars(!urlChanged || document.activeElement === $('address'));
});

listen('tab-opened', ({ id, opener, url, background, private: isPrivate }) => {
  createTab({ id, private: isPrivate, url: url || 'about:blank', background, after: findTab(opener) });
});

listen('popup-blocked', ({ id, url }) => {
  const tab = findTab(id);
  if (!tab) return;
  tab.popup = url;
  if (tab === current) renderBlockedPopup();
});

listen('shortcut', ({ id, url }) => {
  const tab = findTab(id);
  if (!tab) return;
  tab.direct = url;
  if (tab === current) renderBlockedPopup();
});

listen('tab-closed', ({ id }) => {
  const tab = findTab(id);
  if (tab) closeTab(tab);
});

listen('key', ({ key, shift }) => shortcut(key, shift));

// ------------------------------------------------------------ teclado

function focusAddress() {
  invoke('focus_ui');
  $('address').focus();
  $('address').select();
}

function shortcut(key, shift) {
  switch (key) {
    case 't': newTab(); return true;
    case 'n': if (shift) newTab(true); return shift;
    case 'h': toggleHistory(); return true;
    case 'w': closeTab(current); return true;
    case 'l': focusAddress(); return true;
    case 'r': reload(); return true;
    case 'tab': {
      const step = shift ? -1 : 1;
      selectTab(tabs[(tabs.indexOf(current) + step + tabs.length) % tabs.length]);
      return true;
    }
  }
  return false;
}

document.addEventListener('keydown', (e) => {
  const key = e.key.toLowerCase();
  if (e.key === 'F5') {
    e.preventDefault();
    reload();
  } else if (e.altKey && (key === 'arrowleft' || key === 'arrowright')) {
    e.preventDefault();
    action(key === 'arrowleft' ? 'back' : 'forward');
  } else if (e.ctrlKey && !e.altKey) {
    // Sin impresión, búsqueda ni zoom sobre la propia interfaz.
    if (shortcut(key, e.shiftKey) || ['p', 'f', 'g', 'j', 'u', 's', '+', '-', '0', '='].includes(key)) e.preventDefault();
  }
});
document.addEventListener('wheel', (e) => e.ctrlKey && e.preventDefault(), { passive: false });
document.addEventListener('contextmenu', (e) => {
  if (!e.target.matches('input')) e.preventDefault();
});

// ------------------------------------------------------------ barra de navegación

const action = (name) => invoke('tab_action', { id: current.id, action: name });

function reload() {
  if (isHome(current)) return;
  if (current.loading) action('stop');
  else action('reload');
}

$('back').addEventListener('click', () => action('back'));
$('forward').addEventListener('click', () => action('forward'));
$('reload').addEventListener('click', reload);
$('new-tab').addEventListener('click', () => newTab());
$('new-tab').addEventListener('contextmenu', () => newTab(true));
$('new-private').addEventListener('click', () => {
  togglePanel(null);
  newTab(true);
});

$('address-form').addEventListener('submit', (e) => {
  e.preventDefault();
  const value = $('address').value;
  $('address').blur();
  submit(value);
});
$('address').addEventListener('mouseup', () => {
  const box = $('address');
  if (box.dataset.fresh) {
    delete box.dataset.fresh;
    if (box.selectionStart === box.selectionEnd) box.select();
  }
});
$('address').addEventListener('focus', () => ($('address').dataset.fresh = '1'));
$('address').addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    $('address').value = displayUrl(current.url);
    $('address').select();
  }
});

// ------------------------------------------------------------ inicio

$('search-form').addEventListener('submit', (e) => {
  e.preventDefault();
  submit($('search').value);
});
$('mic').addEventListener('click', () => {
  $('search').focus();
  invoke('dictate');
});
$('gmail').addEventListener('click', () => openUrl(current, GMAIL));
$('profile').addEventListener('click', () => togglePanel('settings'));

// ------------------------------------------------------------ paneles y ajustes

function togglePanel(name) {
  for (const id of ['ai', 'settings', 'history']) {
    const panel = $(`${id}-panel`);
    panel.hidden = id !== name || !panel.hidden;
    $(`${id}-btn`)?.classList.toggle('active', !panel.hidden);
  }
  syncLayout();
}

/** Indica a Rust el hueco que queda para la página web. */
function syncLayout() {
  const open = document.querySelector('.panel:not([hidden])');
  const web = open?.id === 'ai-panel';
  invoke('set_layout', {
    top: document.querySelector('header').offsetHeight,
    right: open?.offsetWidth ?? 0,
    sideTop: web ? open.querySelector('.panel-head').getBoundingClientRect().bottom : null,
  });
}

$('ai-btn').addEventListener('click', () => togglePanel('ai'));
$('settings-btn').addEventListener('click', () => togglePanel('settings'));
document.querySelectorAll('.close-panel').forEach((b) => b.addEventListener('click', () => togglePanel(null)));

async function setShield(on, paused = settings.paused) {
  Object.assign(settings, { adblock: on, paused });
  save('settings', settings);
  $('set-adblock').checked = on;
  renderShield();
  await invoke('set_shield', { on, paused });
  if (!isHome(current)) action('reload');
}

$('shield').addEventListener('click', () => {
  const host = hostOf(current.url).replace(/^www\./, '');
  const paused = pausedBy(current.url);
  if (!settings.adblock) setShield(true);
  else if (paused) setShield(true, settings.paused.filter((p) => p !== paused));
  else if (host) setShield(true, [...settings.paused, host]);
});
$('set-adblock').addEventListener('change', (e) => setShield(e.target.checked));

for (const [value, [name]] of Object.entries(ENGINES)) $('set-engine').add(new Option(name, value));
$('set-engine').addEventListener('change', (e) => {
  settings.engine = e.target.value;
  save('settings', settings);
});
$('set-incognito').addEventListener('change', (e) => {
  settings.incognito = e.target.checked;
  save('settings', settings);
  // La pestaña de inicio vacía cambia al momento; las páginas abiertas siguen como estaban.
  if (isHome(current) && !current.warning && current.private !== settings.incognito) {
    const old = current;
    createTab({ after: old, private: settings.incognito });
    closeTab(old);
  }
});
$('set-suspend').addEventListener('change', (e) => {
  settings.suspendMinutes = Number(e.target.value);
  save('settings', settings);
});

let clearing = null;
$('clear-data').addEventListener('click', async () => {
  const cache = $('clear-cache').checked;
  const history = $('clear-history').checked;
  const cookies = $('clear-cookies').checked;
  if (!(cache || history || cookies)) return;
  clearing = { history };
  $('clear-data').disabled = true;
  $('clear-status').textContent = 'Borrando...';
  try {
    await invoke('clear_data', { cache, history, cookies });
  } catch {
    clearDone(false);
  }
});
function clearDone(ok) {
  if (clearing?.history && ok) {
    recents = [];
    clearHistory();
  }
  // Borrar los datos de sitios incluye los de esta interfaz: se vuelven a guardar.
  save('settings', settings);
  save('permissions', permissions);
  save('assistant', assistant);
  saveHistory();
  saveRecents();
  clearing = null;
  $('clear-data').disabled = false;
  $('clear-status').textContent = ok ? 'Datos borrados.' : 'No se pudo borrar. Inténtalo otra vez.';
}
listen('data-cleared', ({ ok }) => clearDone(ok));

const WEEK = 7 * 24 * 3600 * 1000;
let lists = null;
function showLists(info) {
  lists = info;
  $('lists-status').textContent = info.updated
    ? `${(info.ads + info.danger).toLocaleString('es')} dominios. Actualizadas el ${new Date(info.updated).toLocaleDateString('es')}; se renuevan solas cada semana.`
    : 'Solo la lista básica. Actualiza para añadir más anuncios, rastreadores y sitios peligrosos (unos 3 MB).';
}
listen('lists', showLists);
async function updateLists(quiet) {
  $('update-lists').disabled = true;
  if (!quiet) $('lists-status').textContent = 'Descargando...';
  try {
    showLists(await invoke('update_lists'));
  } catch (error) {
    console.error(error);
    if (!quiet) $('lists-status').textContent = 'No se pudieron descargar. Se conservan las que tenías.';
  } finally {
    $('update-lists').disabled = false;
  }
}
$('update-lists').addEventListener('click', () => updateLists(false));
// Solo si ya las descargaste alguna vez, y sin estorbar al arranque.
setTimeout(() => lists?.updated && Date.now() - lists.updated > WEEK && updateLists(true), 60_000);

let update = null;
$('check-updates').addEventListener('click', async () => {
  const button = $('check-updates');
  const say = (text) => ($('update-status').textContent = text);
  button.disabled = true;
  try {
    if (!update) {
      say('Buscando...');
      update = await window.__TAURI__.updater.check({ timeout: 20_000 });
      if (update) button.textContent = `Instalar VicBrow ${update.version}`;
      say(update ? 'VicBrow se cerrará y volverá a abrirse. Las pestañas abiertas no se conservan.' : 'Ya tienes la última versión.');
    } else {
      let total = 0;
      let done = 0;
      say('Descargando...');
      // Al terminar, el instalador cierra VicBrow y lo abre actualizado.
      await update.downloadAndInstall(({ event, data }) => {
        if (event === 'Started') total = data.contentLength ?? 0;
        else if (event === 'Progress') done += data.chunkLength;
        say(event === 'Finished' ? 'Instalando...' : total ? `Descargando, ${Math.round((done / total) * 100)} %` : 'Descargando...');
      });
    }
  } catch (error) {
    console.error(error);
    say(update ? 'No se pudo instalar la actualización. Inténtalo otra vez.' : 'No se pudo buscar. Comprueba la conexión e inténtalo más tarde.');
  } finally {
    button.disabled = false;
  }
});

// ------------------------------------------------------------ ventana

$('win-min').addEventListener('click', () => appWindow.minimize());
$('win-max').addEventListener('click', () => appWindow.toggleMaximize());
$('win-close').addEventListener('click', () => appWindow.close());

let resizeTimer;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(async () => {
    const max = await appWindow.isMaximized();
    setIcon($('win-max'), max ? 'restore' : 'max');
    $('win-max').title = max ? 'Restaurar' : 'Maximizar';
  }, 80);
});

// ------------------------------------------------------------ suspensión de pestañas inactivas

/** Libera las pestañas ocultas más de `minutes` minutos (negativo: según la memoria libre). */
async function sweep(minutes) {
  const released = await invoke('sweep', { minutes });
  for (const id of released) {
    if (id === SIDE) sideReleased();
    const tab = findTab(id);
    if (!tab) continue;
    Object.assign(tab, { suspended: true, loading: false, canBack: false, canForward: false, blocked: 0 });
    if (tab === current) {
      // Se seleccionó justo mientras se liberaba.
      tab.suspended = false;
      openUrl(tab, tab.url);
    }
    renderTab(tab);
  }
  return released.length;
}
setInterval(() => sweep(settings.suspendMinutes), 15_000);

$('free-memory').addEventListener('click', async () => {
  const count = await sweep(0.0001);
  const busy = tabs.filter((t) => t !== current && !isHome(t) && !t.suspended).length;
  const plural = (n, one, many) => (n === 1 ? `1 ${one}` : `${n} ${many}`);
  $('memory-status').textContent =
    (count ? `${plural(count, 'página liberada', 'páginas liberadas')}.` : 'No había nada que liberar.') +
    (busy ? ` ${plural(busy, 'sigue activa', 'siguen activas')} por sonido o descargas.` : '');
});

// ------------------------------------------------------------ arranque

document.querySelectorAll('[data-icon]').forEach((el) => setIcon(el, el.dataset.icon));
$('set-engine').value = settings.engine;
$('set-adblock').checked = settings.adblock;
$('set-incognito').checked = settings.incognito;
$('set-suspend').value = String(settings.suspendMinutes);
window.__TAURI__.app.getVersion().then((v) => ($('version').textContent = `VicBrow ${v}`));
renderRecents();
invoke('ui_ready', { adblock: settings.adblock, paused: settings.paused }).then(() => {
  syncLayout();
  createTab({ private: settings.incognito });
  $('search').focus();
});
