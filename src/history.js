'use strict';
// Historial: solo en este equipo, en el almacenamiento de la interfaz.

const MAX_HISTORY = 2000;
const HISTORY_DAYS = 90;
const HISTORY_PAGE = 100;

/** @type {{url:string,title:string,time:number}[]} De la más reciente a la más antigua. */
let visits = load('history', []);
let shown = HISTORY_PAGE;

const historyOpen = () => !$('history-panel').hidden;
const dayOf = (time) => new Date(time).toDateString();

function saveHistory() {
  save('history', visits);
  if (historyOpen()) renderHistory();
}

function addVisit(tab) {
  clearTimeout(tab.visitTimer);
  if (tab.private || !/^https?:/i.test(tab.url)) return;
  const time = Date.now();
  // Volver el mismo día a una página la sube, no la repite.
  visits = [
    { url: tab.url, title: tab.title, time },
    ...visits.filter((v) => (v.url !== tab.url || dayOf(v.time) !== dayOf(time)) && time - v.time < HISTORY_DAYS * 86_400_000),
  ].slice(0, MAX_HISTORY);
  saveHistory();
}

/** Webs que cambian de dirección sin cargar otra página, como YouTube. Se espera a que se quede quieta. */
function addVisitLater(tab) {
  clearTimeout(tab.visitTimer);
  const { url } = tab;
  tab.visitTimer = setTimeout(() => tabs.includes(tab) && tab.url === url && addVisit(tab), 3000);
}

function titleVisit(tab) {
  const visit = visits.find((v) => v.url === tab.url);
  if (tab.private || !tab.title || !visit || visit.title === tab.title) return;
  visit.title = tab.title;
  saveHistory();
}

function clearHistory() {
  for (const tab of tabs) clearTimeout(tab.visitTimer);
  visits = [];
  saveHistory();
}

function dayLabel(time) {
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  if (dayOf(time) === dayOf(Date.now())) return 'Hoy';
  if (dayOf(time) === dayOf(yesterday)) return 'Ayer';
  return new Date(time).toLocaleDateString('es', { weekday: 'long', day: 'numeric', month: 'long' });
}

function visitRow(visit) {
  const row = document.createElement('div');
  row.className = 'visit';
  row.innerHTML = `<button class="visit-open"><span></span><small></small></button><button class="icon-btn" title="Quitar del historial">${ICONS.close}</button>`;
  const [open, remove] = row.children;
  open.title = `${visit.title}\n${visit.url}`;
  open.children[0].textContent = visit.title || visit.url;
  open.children[1].textContent = `${new Date(visit.time).toLocaleTimeString('es', { hour: '2-digit', minute: '2-digit' })} · ${siteKey(visit.url)}`;
  open.addEventListener('click', () => openUrl(current, visit.url));
  open.addEventListener('auxclick', (e) => {
    if (e.button === 1) openUrl(createTab({ background: true, after: current, private: current.private }), visit.url);
  });
  remove.addEventListener('click', () => {
    visits = visits.filter((v) => v !== visit);
    saveHistory();
  });
  return row;
}

function renderHistory() {
  const words = $('history-search').value.toLowerCase().split(/\s+/).filter(Boolean);
  const found = visits.filter((v) => words.every((w) => `${v.title} ${v.url}`.toLowerCase().includes(w)));
  const rows = [];
  let day = '';
  for (const visit of found.slice(0, shown)) {
    const label = dayLabel(visit.time);
    if (label !== day) {
      const heading = document.createElement('h3');
      heading.textContent = day = label;
      rows.push(heading);
    }
    rows.push(visitRow(visit));
  }
  $('history-list').replaceChildren(...rows);
  $('history-empty').hidden = found.length > 0;
  $('history-empty').textContent = words.length ? 'No hay resultados.' : 'Aún no hay páginas visitadas.';
  $('history-more').hidden = found.length <= shown;
}

function toggleHistory() {
  togglePanel('history');
  if (!historyOpen()) {
    // Sin el panel a la vista no hace falta conservar las filas.
    $('history-list').replaceChildren();
    return;
  }
  shown = HISTORY_PAGE;
  $('history-search').value = '';
  renderHistory();
  invoke('focus_ui');
  $('history-search').focus();
}

$('open-history').addEventListener('click', toggleHistory);
$('history-search').addEventListener('input', () => {
  shown = HISTORY_PAGE;
  renderHistory();
});
$('history-more').addEventListener('click', () => {
  shown += HISTORY_PAGE;
  renderHistory();
});
$('history-clear').addEventListener('click', () => {
  // Los datos que se borran, y si también las cookies, se eligen en Ajustes.
  togglePanel('settings');
  $('clear-data').scrollIntoView({ block: 'center' });
});
