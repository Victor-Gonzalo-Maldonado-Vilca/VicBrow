'use strict';
// Panel de IA: el agente propio (agent.js) o la web de otro asistente, con la cuenta de la
// persona. Las webs comparten una vista; se conserva la última conversación de cada una.

const SIDE = 0; // Identificador reservado en browser.rs.

const AGENT = 'vicbrow';

const ASSISTANTS = {
  [AGENT]: ['VicBrow IA'],
  chatgpt: ['ChatGPT', 'https://chatgpt.com/'],
  claude: ['Claude', 'https://claude.ai/new'],
  gemini: ['Gemini', 'https://gemini.google.com/app'],
};

let assistant = load('assistant', 'chatgpt');
if (!ASSISTANTS[assistant]) assistant = 'chatgpt';

const lastUrls = {};
let sideLoaded = false;

const aiOpen = () => !$('ai-panel').hidden;

function loadAssistant(url = lastUrls[assistant] ?? ASSISTANTS[assistant][1]) {
  if (assistant === AGENT) return;
  sideLoaded = true;
  $('ai-status').textContent = `Cargando ${ASSISTANTS[assistant][0]}...`;
  invoke('navigate', { id: SIDE, url }).catch((error) => {
    sideLoaded = false;
    $('ai-status').textContent = String(error);
  });
}

listen('tab', ({ id, url }) => {
  if (id !== SIDE || !url || assistant === AGENT) return;
  // Las páginas de inicio de sesión de otros sitios no cuentan como conversación.
  if (siteKey(url) === siteKey(ASSISTANTS[assistant][1])) lastUrls[assistant] = url;
});

/** La vista se liberó por inactividad con el panel cerrado. */
function sideReleased() {
  sideLoaded = false;
  if (aiOpen()) loadAssistant();
}

/** Muestra el agente o el hueco de la web, según el asistente elegido. */
function showAssistant() {
  const agent = assistant === AGENT;
  $('agent').hidden = !agent;
  $('ai-status').hidden = agent;
  $('ai-reload').hidden = agent;
  syncLayout();
  if (agent && aiOpen()) {
    invoke('focus_ui');
    $('ai-input').focus();
  }
}

$('ai-btn').addEventListener('click', () => {
  showAssistant();
  if (aiOpen() && !sideLoaded) loadAssistant();
});
$('ai-model').addEventListener('change', (e) => {
  assistant = e.target.value;
  save('assistant', assistant);
  showAssistant();
  loadAssistant();
});
$('ai-new').addEventListener('click', () => (assistant === AGENT ? newChat() : loadAssistant(ASSISTANTS[assistant][1])));
// Navegar de nuevo, y no solo recargar, también sirve si la vista no llegó a crearse.
$('ai-reload').addEventListener('click', () => loadAssistant());

for (const [id, [name]] of Object.entries(ASSISTANTS)) $('ai-model').add(new Option(name, id));
$('ai-model').value = assistant;
showAssistant();
