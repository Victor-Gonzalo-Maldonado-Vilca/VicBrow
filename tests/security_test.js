'use strict';
const $ = (id) => document.getElementById(id);
const add = (tag, src) => document.body.append(Object.assign(document.createElement(tag), { src, hidden: true }));

// 1. Anuncios y rastreadores ficticios.
add('script', 'http://ads.vicbrow.test/banner.js');
add('iframe', 'http://ads.vicbrow.test/marco.html');
add('img', 'http://tracker.vicbrow.test/pixel.gif?usuario=1');
$('track').onclick = () => {
  add('img', `http://tracker.vicbrow.test/pixel.gif?${Math.random()}`);
  $('ads').textContent = 'Enviado: el contador del escudo debe subir en 1.';
};

// 3. Ventanas.
setTimeout(() => {
  const opened = window.open('https://example.com/sola');
  $('auto').textContent = opened ? 'MAL: se abrió una ventana sola.' : 'Bien: la ventana automática no se abrió.';
}, 500);
$('popup').onclick = () => window.open('https://example.com/publicidad');

// 4. Capa invisible.
$('under').onclick = () => ($('layer-result').textContent = 'Bien: el clic llegó al botón real.');
$('layer').onclick = () => ($('layer-result').textContent = 'MAL: la capa recibió el clic.');

// 8. Descargas.
const download = (name, text) => {
  const url = URL.createObjectURL(new Blob([text]));
  Object.assign(document.createElement('a'), { href: url, download: name }).click();
};
$('bat').onclick = () => download('prueba.bat', '@echo Archivo de prueba de VicBrow\r\n@pause\r\n');
$('txt').onclick = () => download('prueba.txt', 'Archivo de prueba de VicBrow');

// 9. Permisos.
const say = (text) => ($('perm').textContent = text);
$('geo').onclick = () => navigator.geolocation.getCurrentPosition(() => say('Ubicación: permitida'), (e) => say(`Ubicación: ${e.code === 1 ? 'denegada' : 'permitida, pero no disponible'}`));
$('note').onclick = async () => say(`Notificaciones: ${(await Notification.requestPermission()) === 'granted' ? 'permitidas' : 'denegadas'}`);
$('cam').onclick = () => navigator.mediaDevices.getUserMedia({ video: true }).then(
  (s) => { s.getTracks().forEach((t) => t.stop()); say('Cámara: permitida'); },
  (e) => say(`Cámara: ${e.name === 'NotAllowedError' ? 'denegada' : `permitida, pero no disponible (${e.name})`}`));
$('clip').onclick = () => navigator.clipboard.readText().then(() => say('Portapapeles: permitido'), () => say('Portapapeles: denegado'));

// 10. Aislamiento.
(async () => {
  const api = ['__TAURI__', '__TAURI_INTERNALS__', '__TAURI_INVOKE__'].filter((k) => k in window);
  const host = !!window.chrome?.webview?.hostObjects && (await window.chrome.webview.hostObjects.app.then(() => true, () => false));
  const ipc = await fetch('http://ipc.localhost/navigate', { method: 'POST', body: '{}' }).then((r) => r.ok, () => false);
  $('ipc').textContent = api.length || host || ipc ? `MAL: accesible (${[...api, host && 'objetos', ipc && 'ipc'].filter(Boolean)}).` : 'Bien: sin acceso a VicBrow.';
})();
