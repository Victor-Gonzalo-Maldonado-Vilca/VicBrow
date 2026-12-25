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
  src/browser.rs         Pestañas sobre WebView2 y suspensión
  src/adblock.rs         Filtro de anuncios
  src/blocklist.txt      Lista de dominios bloqueados (editable)
  src/hide_ads.js        Oculta los huecos de los anuncios
  src/popups.rs          Ventanas y redirecciones no pedidas
  src/youtube.js         Quita los anuncios de los vídeos de YouTube
```

## Cómo ahorra memoria

- La página de inicio y las barras comparten una única WebView; una pestaña vacía no crea ninguna.
- Todas las pestañas usan el mismo entorno WebView2 y comparten procesos.
- Una pestaña oculta pasa a modo de memoria baja y se congela tras un minuto.
- Al cumplirse el tiempo de suspensión, su WebView se destruye. En modo automático (por defecto) son 30 minutos con memoria de sobra, 5 si queda menos del 30 % libre y 1 si queda menos del 15 %, de dos en dos y empezando por la más antigua. **Ajustes → Liberar memoria** lo hace al momento. Solo quedan URL, título e icono, y la página se recarga al volver. Se pierden el historial atrás/adelante de esa pestaña y los formularios a medio rellenar.
- Las pestañas que reproducen sonido o descargan archivos no se suspenden.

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

- El bloqueo es por dominios y rutas, y oculta los huecos más comunes (`src-tauri/src/hide_ads.js`). Los anuncios de los vídeos de YouTube se quitan con `src-tauri/src/youtube.js`; si YouTube cambia su reproductor pueden volver a salir hasta que se actualice ese archivo. Cuando tocaba un anuncio, YouTube puede tardar unos segundos en empezar el vídeo.
- Con el escudo activado se bloquean las ventanas y saltos a otros sitios que no correspondan al enlace pulsado (`src-tauri/src/popups.rs`). La barra de direcciones avisa y permite abrirlos. No detecta un enlace invisible que cubra la página si su destino no es publicidad conocida.
- Las pestañas abiertas no se restauran al reiniciar.
