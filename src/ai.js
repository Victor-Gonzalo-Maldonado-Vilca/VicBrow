'use strict';
// Panel de IA: la web de cada asistente, con la cuenta de la persona. Una sola vista para los
// tres; al cambiar se conserva la dirección de la última conversación de cada uno.

const SIDE = 0; // Identificador reservado en browser.rs.

const ASSISTANTS = {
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
  sideLoaded = true;
  $('ai-status').textContent = `Cargando ${ASSISTANTS[assistant][0]}...`;
  invoke('navigate', { id: SIDE, url, private: false }).catch((error) => {
    sideLoaded = false;
    $('ai-status').textContent = String(error);
  });
}

listen('tab', ({ id, url }) => {
  if (id !== SIDE || !url) return;
  // Las páginas de inicio de sesión de otros sitios no cuentan como conversación.
  if (siteKey(url) === siteKey(ASSISTANTS[assistant][1])) lastUrls[assistant] = url;
});

/** La vista se liberó por inactividad con el panel cerrado. */
function sideReleased() {
  sideLoaded = false;
  if (aiOpen()) loadAssistant();
}

$('ai-btn').addEventListener('click', () => {
  if (aiOpen() && !sideLoaded) loadAssistant();
});
$('ai-model').addEventListener('change', (e) => {
  assistant = e.target.value;
  save('assistant', assistant);
  loadAssistant();
});
$('ai-new').addEventListener('click', () => loadAssistant(ASSISTANTS[assistant][1]));
// Navegar de nuevo, y no solo recargar, también sirve si la vista no llegó a crearse.
$('ai-reload').addEventListener('click', () => loadAssistant());

for (const [id, [name]] of Object.entries(ASSISTANTS)) $('ai-model').add(new Option(name, id));
$('ai-model').value = assistant;
