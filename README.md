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
  ai.js                  Panel de IA: elige entre el agente y las webs
  agent.js               VicBrow IA: herramientas, permisos y conversación
  ai-providers.js        Formato de las API de Claude, GPT y Gemini
  icons.js               Iconos SVG
  assets/logo.webp       Logotipo recortado con transparencia
src-tauri/
  tauri.conf.json        Versión, ventana sin bordes e instalador
  capabilities/          Permisos: solo la interfaz puede llamar a Rust
  src/main.rs            Arranque
  src/browser.rs         Pestañas sobre WebView2 y suspensión
  src/ai.rs              Claves y conexión con los proveedores de IA
  src/adblock.rs         Filtro de anuncios
  src/blocklist.txt      Lista de dominios bloqueados (editable)
```

## Cómo ahorra memoria

- La página de inicio y las barras comparten una única WebView; una pestaña vacía no crea ninguna.
- Todas las pestañas usan el mismo entorno WebView2 y comparten procesos.
- Una pestaña oculta pasa a modo de memoria baja y se congela tras un minuto.
- Al cumplirse el tiempo de suspensión (5 minutos por defecto) su WebView se destruye. Solo quedan URL, título e icono, y la página se recarga al volver. Se pierden el historial atrás/adelante de esa pestaña y los formularios a medio rellenar.
- Las pestañas que reproducen sonido o descargan archivos no se suspenden.

## Asistente de IA

El botón del destello abre el panel. En la lista de arriba se elige el asistente:

- **ChatGPT, Claude y Gemini**: su web, con tu cuenta y sin clave API. No ven las páginas que tienes abiertas.
- **VicBrow IA**: chat propio que lee la página visible, busca en la web y abre, cambia o cierra pestañas. No hace clic ni rellena formularios. Necesita una clave API de Gemini, Claude o GPT, que se añade en Ajustes.

Sobre VicBrow IA:

- Las claves se guardan en el Administrador de credenciales de Windows y solo se envían a su proveedor.
- Lo que escribes y las páginas que lee se envían al proveedor elegido. La conversación no se guarda en el PC.
- Pide permiso para leer una pestaña que no estás viendo, para abrir direcciones de tu red local y, después de haber leído una web, para abrir direcciones que no aparecían en ella.
- Los modelos están en las listas `models` de `src/ai-providers.js`.
- En las compilaciones de desarrollo, `VICBROW_AI_BASE` desvía las peticiones a un servidor simulado.

Al cerrar el panel, la web del asistente se congela y se libera igual que una pestaña inactiva.

## Limitaciones de la 0.1.0

- El bloqueo es por dominios y rutas: no oculta huecos ni elimina los anuncios dentro de los vídeos de YouTube.
- «Buscar actualizaciones» es un marcador de posición. Para activarlo, añade `tauri-plugin-updater` y sustituye el `TODO` de `src/main.js`.
- Las pestañas abiertas no se restauran al reiniciar.
