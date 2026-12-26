# VicBrow

Navegador de escritorio minimalista para Windows. Tauri v2 (Rust), el WebView2 del sistema y HTML/CSS/JavaScript puro, sin frameworks.

## Requisitos

| Herramienta | Comprobar | Instalar |
| --- | --- | --- |
| Node.js 20 o superior | `node -v` | `winget install OpenJS.NodeJS.LTS` |
| Rust (MSVC) | `rustc -V` | `winget install Rustlang.Rustup` |
| Compilador de C++ | Visual Studio Installer → «Desarrollo para el escritorio con C++» | `winget install Microsoft.VisualStudio.2022.BuildTools` y elegir esa opción |
| Windows SDK | Carpeta `C:\Program Files (x86)\Windows Kits\10\Lib` | `winget install Microsoft.WindowsSDK.10.0.26100` |
| WebView2 | Incluido en Windows 11 | `winget install Microsoft.EdgeWebView2Runtime` |

Después de instalar Rust, abre una terminal nueva para que reconozca `cargo`.

## Uso

```powershell
npm install
```

Ejecutar en desarrollo:

```powershell
npm run tauri dev
```

Compilar el instalador, que queda en `src-tauri\target\release\bundle\nsis\`:

```powershell
npm run tauri build
```

## Estructura

```
assets/logo.png          Logotipo original
src/                     Interfaz
  index.html, styles.css
  main.js                Pestañas, navegación, recientes y ajustes
  ai.js                  Panel lateral con el asistente elegido
  icons.js               Iconos SVG
  assets/logo.webp       Logotipo recortado con transparencia
src-tauri/
  tauri.conf.json        Versión, ventana sin bordes e instalador
  tauri.release.conf.json  Firma de las versiones publicadas
  capabilities/          Permisos: solo la interfaz puede llamar a Rust
  src/main.rs            Arranque
  resources/blocklist.txt  Lista incluida: dominios, rutas o formato hosts
  src/browser.rs         Pestañas sobre WebView2 y suspensión
  src/browser/guard.rs   HTTPS primero, sitios peligrosos, descargas, permisos y borrado
  src/adblock.rs         Filtro con la lista incluida
  src/lists.rs           Listas grandes descargables
  src/popups.rs          Ventanas y redirecciones no pedidas
  src/privacy.rs         Seguimiento en direcciones, HTTPS y acortadores
  src/pages/             Guiones que se instalan en las páginas
tests/                   Página de pruebas de seguridad y su guía
```

## Cómo ahorra memoria

- La página de inicio y las barras comparten una única WebView; una pestaña vacía no crea ninguna.
- Todas las pestañas usan el mismo entorno WebView2 y comparten procesos.
- Una pestaña oculta pasa a modo de memoria baja y se congela tras un minuto.
- Al cumplirse el tiempo de suspensión, su WebView se destruye. En modo automático (por defecto) son 30 minutos con memoria de sobra, 5 si queda menos del 30 % libre y 1 si queda menos del 15 %, de dos en dos y empezando por la más antigua. **Ajustes → Liberar memoria** lo hace al momento. Solo quedan URL, título e icono, y la página se recarga al volver. Se pierden el historial atrás/adelante de esa pestaña y los formularios a medio rellenar.
- Las pestañas que reproducen sonido o descargan archivos no se suspenden.

## Seguridad y privacidad

- **Escudo:** muestra cuántos elementos ha bloqueado en la página. Al pulsarlo se pausa en ese sitio; el interruptor general está en Ajustes.
- **Listas:** la incluida funciona desde el primer momento. **Ajustes → Actualizar listas** añade unos 100.000 dominios de [StevenBlack](https://github.com/StevenBlack/hosts) (anuncios) y [malware-filter](https://gitlab.com/malware-filter) (virus y phishing), que ocupan 1 MB de memoria. Después se renuevan solas cada semana. SmartScreen de Microsoft sigue activo.
- **HTTPS primero:** las direcciones `http://` se abren con `https://`. Si el sitio no lo admite, o tarda más de 6 segundos, avisa antes de continuar. Los equipos de la red local quedan fuera.
- **Descargas:** los archivos que pueden ejecutar código piden confirmación, igual que las descargas que empiezan sin haber tocado la página.
- **Permisos:** cámara, micrófono, ubicación, notificaciones, portapapeles y sensores siempre preguntan. La respuesta se recuerda por sitio, solo con HTTPS y fuera del modo incógnito. Las notificaciones que se piden nada más entrar se deniegan sin preguntar.
- **Seguimiento:** se quitan `utm_*`, `fbclid`, `gclid` y similares de las direcciones, y WebView2 usa su prevención de seguimiento estricta.
- **Modo incógnito:** `Ctrl+Mayús+N`, clic derecho en «+» o Ajustes, donde también se puede activar siempre. No guarda historial, cookies ni caché; los archivos descargados sí se quedan. No se libera para ahorrar memoria, porque perdería la sesión.
- **Historial:** `Ctrl+H` o Ajustes. Guarda en el equipo las últimas 2000 visitas de los últimos 90 días, con buscador; el incógnito no aparece.
- **Aislamiento:** las páginas no tienen acceso a Tauri. La interfaz solo puede llamar a los comandos de `capabilities/default.json`, sin `fs`, `shell` ni `http`, y su CSP solo admite archivos propios.

Para comprobarlo, sigue [tests/README.md](tests/README.md).

## Asistente de IA

El botón del destello abre un panel con la web de ChatGPT, Claude o Gemini. Inicias sesión con tu cuenta y no hace falta ninguna clave API. El asistente no ve las páginas que tienes abiertas: copia y pega el texto que quieras consultar.

Al cerrar el panel, su vista se congela y se libera igual que una pestaña inactiva. Para añadir otro asistente, edita `ASSISTANTS` en `src/ai.js`.

## Publicar una versión

VicBrow busca versiones nuevas en las [Releases](https://github.com/Victor-Gonzalo-Maldonado-Vilca/VicBrow/releases) de GitHub desde **Ajustes → Buscar actualizaciones**. Con los cambios ya guardados en un commit:

```powershell
npm version patch
git push --follow-tags
```

`npm version` sube el número en `package.json` y crea la etiqueta. Al recibirla, GitHub compila, firma y publica el instalador (`.github/workflows/publicar.yml`).

Solo la primera vez: guarda el contenido de `%USERPROFILE%\.tauri\vicbrow.key` como secreto `TAURI_SIGNING_PRIVATE_KEY` del repositorio (Settings → Secrets and variables → Actions). Haz una copia de ese archivo y no lo subas nunca: sin él, las instalaciones existentes no aceptarán más actualizaciones.

## Limitaciones

- Las páginas no se mueven de lado con el panel táctil ni vuelven atrás al deslizar (`src-tauri/src/pages/scroll.js`). Las que son mucho más anchas que la ventana sí se pueden desplazar.
- Los huecos de anuncios más comunes se ocultan con `src-tauri/src/pages/hide_ads.js`. Los anuncios de los vídeos de YouTube se quitan con `src-tauri/src/pages/youtube.js`; si YouTube cambia su reproductor pueden volver a salir hasta que se actualice ese archivo. A cambio, YouTube retrasa muchos vídeos: suelen tardar de 5 a 14 segundos en empezar, en vez de 1 o 2. Quien prefiera los anuncios puede pulsar el escudo en YouTube para pausarlo solo ahí.
- Con el escudo activado se bloquean las ventanas y saltos a otros sitios que no correspondan al enlace pulsado (`src-tauri/src/popups.rs`). La barra de direcciones avisa y permite abrirlos. Las capas invisibles se reconocen por su tamaño y transparencia (`src-tauri/src/pages/guard.js`), así que alguna puede escaparse.
- WebView2 no permite bloquear todas las cookies de terceros: la prevención estricta bloquea las de rastreadores conocidos.
- Las ventanas pequeñas de inicio de sesión o pago las abre WebView2 directamente y no pasan por los avisos de VicBrow.
- Las pestañas abiertas no se restauran al reiniciar.
