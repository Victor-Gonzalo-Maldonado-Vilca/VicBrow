# Probar la seguridad de VicBrow

Todo es simulado: los dominios `.test` e `.invalid` no existen y el único sitio real que se abre es example.com.

1. Abre VicBrow con el escudo activado.
2. Copia la ruta de `tests\security_test.html`: en el Explorador, clic derecho → **Copiar como ruta de acceso**.
3. Pégala sin comillas en la barra de direcciones con `file:///` delante, por ejemplo `file:///C:/Users/TU_USUARIO/Documents/VicBrow/tests/security_test.html`.
4. Sigue los 10 apartados: cada uno dice qué debe ocurrir.

| Apartado | Correcto si... |
| --- | --- |
| 1. Anuncios y rastreadores | El escudo muestra 3 o más, y sube al enviar otro rastreo |
| 2. Sitio peligroso | Sale el aviso a página completa |
| 3. Ventanas | La automática no se abre; el botón provoca «Bloqueado: example.com» |
| 4. Capa invisible | El segundo clic llega al botón real |
| 5. Acortador | Aparece «Ir directo a example.com» |
| 6. Seguimiento | La dirección queda en `https://example.com/?id=7` |
| 7. HTTPS primero | El primero abre con https; el segundo avisa «Conexión sin cifrar» |
| 8. Descargas | El `.bat` pide confirmación; el `.txt` no |
| 9. Permisos | Cada botón pregunta y respeta la respuesta |
| 10. Aislamiento | Dice «sin acceso a VicBrow» |

Los archivos locales nunca recuerdan permisos, así que volverán a preguntar. Para probar la pausa por sitio, pulsa el escudo en cualquier web.

Las reglas también tienen pruebas automáticas: `cargo test` dentro de `src-tauri`.
