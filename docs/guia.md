# Guía de Vermar

Launcher ligero tipo Raycast para Windows 11, escrito en Rust con [Slint](https://slint.dev).

- Se queda en segundo plano y muestra u oculta la ventana con un atajo global (por defecto la **tecla Windows** sola, en lugar del menú Inicio; Inicio sigue en Ctrl+Esc).
- Busca apps, calcula, convierte unidades y monedas, ejecuta comandos del sistema y busca en la web.
- Historial del portapapeles, búsqueda de archivos, snippets (textos guardados) y selector de emoji.
- Tus propios comandos con scripts (`.ps1`, `.bat`, `.cmd`, `.py`), sin recompilar.
- Ícono en la bandeja, inicio con Windows e instalador por usuario (sin administrador).
- Meta: menos de 50 MB de RAM en reposo y menos de 100 ms para aparecer.

## Uso

| Tecla | Acción |
|---|---|
| `Win` | Mostrar u ocultar |
| `↑` `↓` / `RePág` `AvPág` | Moverse por la lista |
| `Enter` | Acción principal (su nombre aparece abajo a la derecha) |
| `Ctrl+Enter` | Segunda acción (la primera de `Ctrl+K`) |
| `Ctrl+1` … `Ctrl+9` | Ejecutar el resultado de esa posición (el número se ve a la derecha de cada fila) |
| `Ctrl+K` | Panel de acciones del resultado. Escribe para filtrarlas |
| `Ctrl+,` | Ajustes de Vermar |
| `Esc` | Cerrar el panel de acciones, el menú o la ventana |

El resaltado sigue al mouse, igual que las flechas: si mueves el mouse, se selecciona la fila
que está debajo; si usas el teclado con el mouse quieto, manda el teclado.

El botón de tres líneas, abajo a la izquierda, abre el menú de Vermar hacia arriba: Ajustes
(`Ctrl+,`), Acerca de Vermar, Abrir carpeta de configuración, Recargar Vermar y Salir. Tiene
un buscador abajo; se maneja con flechas y Enter o con el mouse, y se cierra con `Esc` o con un
clic fuera.

Con la barra vacía, Vermar muestra dos secciones:

- **Sugerencias**: las 6 apps, comandos o archivos que más usas, ordenados por frecuencia y
  recencia (el conteo y la fecha del último uso están en `%APPDATA%\vermar\usage.toml`).
- **Comandos**: todos los comandos disponibles (sistema, Vermar, modos, scripts), con su
  categoría en gris al lado del nombre y el tipo a la derecha.

Al escribir, todo se mezcla en una sola lista con el ranking de siempre. La calculadora y las
conversiones aparecen en una tarjeta grande arriba de la lista, y los modos con prefijo
(`cb `, `f `…) muestran su nombre a la derecha de la barra.

Ejemplos de lo que puedes escribir:

| Escribes | Resultado |
|---|---|
| `chrome` | Abre Google Chrome (búsqueda difusa: `gch` también sirve) |
| `2,5 * (3 + 4)` | `17,5` (Enter lo copia) |
| `200 * 15%` | `30` |
| `10 km a mi` | `6,2137… mi` |
| `100 usd` | El valor en la moneda de tu país (o la que elijas en Ajustes) |
| `50 eur en usd` | Conversión entre cualquier par de monedas |
| `yt lofi` | Busca "lofi" en YouTube |
| `docs.rs` | Abre el sitio |
| `apagar`, `bloquear`, `vaciar papelera` | Comandos del sistema (los peligrosos preguntan antes) |
| `subir volumen`, `silenciar`, `volumen 40` | El volumen del equipo, el de Windows (el de Spotify va con `sp vol 40`) |

### Modos con prefijo

Si la búsqueda empieza con uno de estos prefijos **seguido de un espacio**, solo se ven los
resultados de ese modo. Sin el espacio (`s` sola) se sigue buscando normal.

| Escribes | Resultado |
|---|---|
| `cb ` | Historial del portapapeles, lo más reciente primero. `cb factura` lo filtra. **Enter pega** en la ventana donde estabas |
| `f informe` | Archivos y carpetas cuyo nombre se parece a "informe". Con `\` o `/` busca en la ruta: `f tesis/final` |
| `k ` (o `kill `) | Apps abiertas con su ícono, memoria y CPU, de la que más memoria usa a la que menos (los procesos de una app van juntos). `k brave` filtra. Enter cierra; `Ctrl+Enter` fuerza el cierre |
| `tr hola mundo` (o `traducir …`) | La traducción aparece mientras escribes: del español al inglés y de otro idioma al español. `>fr` o `>francés` (o `fr:` adelante) elige el idioma. Enter copia; `Ctrl+Enter` pega |
| `code ` (o `proyectos `) | Proyectos recientes de VS Code, Antigravity, Cursor, Windsurf, VSCodium o Trae (los que tengas instalados), del más reciente al más viejo. `code php` filtra. Enter lo abre en el editor donde lo usaste por última vez |
| `color ` (o `colores `) | Las vistas de Colores, armadas como las de Raycast (flecha para volver y en la barra solo lo que buscas). **Organizar colores**: cuadrícula con tus **Favoritos**, tus grupos y el **Historial** (hasta 50), el código (y tu nombre propio al lado, `#122A44 Azul de la marca`) y la fecha en que lo elegiste. Enter copia en el formato elegido en Ajustes; `Ctrl+K`, en el orden de Raycast: pegar en la app activa, copiar como cualquier formato (`Ctrl+Shift+C`), editar nombre (`Ctrl+E`), agregar o quitar de favoritos (`Ctrl+Shift+F`), subir o bajar el favorito (`Ctrl+Shift+↑` / `↓`), borrar el color (`Ctrl+X`) o todos (`Ctrl+Shift+X`), con confirmación, y mover a un grupo (`Ctrl+Shift+M`; con `/` va dentro de otro: `Trabajo/Web`), que se puede copiar, renombrar o borrar. Con **Selección múltiple** (arriba a la derecha) se marcan varios (`Ctrl+S`, todos con `Ctrl+Shift+A`) para moverlos juntos o copiarlos como lista, JSON, clases o variables CSS. **Extraer colores de una imagen** (`color extraer`): hasta 40 colores de la imagen seleccionada en el Explorador o el escritorio. **Rueda de colores** (`color rueda`): todos los tonos, para elegir uno con la lupa. **Colores favoritos** (`color favoritos`): lista con el código, tu nombre y hace cuánto lo elegiste. **Convertir color** (`color convertir`): una fila por formato (el último que copiaste va primero); lee HEX, RGB, HSL, HSV, OKLCH, LCH, `color(display-p3 …)` y nombres. **Nombres de colores** (`color nombres #ff8800`): los nombres más parecidos con el código en una etiqueta de su color, por grupo (Básicos y HTML, 5 de cada uno o los que elijas en Ajustes) o todos por parecido |
| `svgl ` (o `logo `) | Cuadrícula de logos de [svgl.app](https://svgl.app), como en Raycast: 6 por fila con su nombre, por categoría, con "Fijados" y "Usados recientemente" arriba y un filtro de categorías arriba a la derecha. `svgl git` busca. Enter copia el SVG; `Ctrl+K`: la otra variante (clara u oscura), el logo con nombre, guardarlo en Descargas, copiar la dirección, abrir el sitio o fijarlo |
| `gf ` (o `fuentes `, `fonts `) | Cuadrícula de [Google Fonts](https://fonts.google.com), como en Raycast: 5 fichas grandes por fila, cada una con el nombre de la familia escrito con esa misma fuente, por categoría (Sans serif, Serif, Display, Manuscritas, Monoespaciadas) y de la más usada a la menos, con "Fijadas" y "Usadas recientemente" arriba y un filtro de categorías. `gf roboto` busca (también por diseñador). Enter copia el `<link>` para tu página; `Ctrl+K`: el `@import`, la regla `font-family`, el nombre, la dirección del CSS, guardar los `.ttf` en Descargas, verla en Google Fonts o fijarla |
| `sp ` (o `spotify `) | **Ahora suena** en Spotify: carátula, canción, artista y una barra de progreso que avanza sola. Enter (o el botón verde) pausa o sigue; debajo, siguiente, anterior, aleatorio, repetir, copiar la canción y abrir Spotify. `sp bad bunny` abre esa búsqueda en la app de Spotify |
| `zoom ` | Tus reuniones de **Zoom** guardadas y los comandos para entrar, empezar o programar una. `zoom 123 4567 8901` (o pegar el enlace o la invitación, también sin el prefijo) entra a esa reunión |
| `store ` (o `tienda `) | **Tienda**: las herramientas que se instalan aparte (Spotify, Colores, SVG Logos…). Filtro de categorías arriba a la derecha (`Ctrl+P`), Enter abre la página de detalle y ahí Enter instala o desinstala |
| `e corazón` | Emoji por nombre en español (los más usados) o en inglés (todos). Enter lo pega |
| `s ` | Todos tus snippets. También aparecen al escribir su palabra clave sin prefijo |

Los archivos también salen **sin prefijo**: desde 3 letras, la búsqueda normal muestra hasta 6
archivos cuyo nombre contiene todas las palabras que escribiste (sin importar tildes ni
mayúsculas), debajo de apps y comandos. Se indexan Escritorio, Documentos, Descargas, Imágenes,
Música y Videos (donde Windows los tenga, también dentro de OneDrive) y todas tus cuentas de
OneDrive, más las carpetas que agregues en Ajustes.

También puedes llegar a cada modo buscando su comando: "Historial del portapapeles", "Buscar
archivos", "Buscar emoji", "Snippets" o "Cerrar procesos", "Traducir", "Proyectos recientes", los de Colores ("Elegir color", "Extraer colores de una imagen", "Organizar colores", "Colores favoritos", "Convertir color", "Nombres de colores", "Rueda de colores"), "SVG Logos" o "Buscar fuentes". Los proyectos también aparecen
en la búsqueda normal al escribir su nombre (debajo de las apps).

Con `Ctrl+K`:
- **Portapapeles**: pegar, copiar, borrar la entrada o borrar todo el historial (pide elegirlo dos veces).
- **Archivos**: abrir, mostrar en la carpeta o copiar la ruta.
- **Procesos**: cerrar, forzar cierre, mostrar el `.exe` en la carpeta, copiar la ruta o los PID.
- **Traducir**: copiar, pegar, copiar el original o abrir en Google Traductor.
- **Proyectos**: abrir en otro de tus editores, en el Explorador o copiar la ruta.
- **Zoom**: entrar desde el navegador, copiar el enlace o borrar la reunión guardada.
- **Colores**: copiar en cualquier formato, pegar, poner un nombre, favoritos, grupos, borrar uno o todos (pide confirmar).

**SVG Logos** usa la misma cuadrícula que los emojis (flechas, mouse y `Ctrl+K`). Baja el catálogo de svgl.app (unos 680 logos, ~130 KB) la primera vez
y lo renueva cada 7 días; buscar es local, sin internet en cada tecla. Cada SVG se baja solo
cuando su ficha se ve y queda en `%LOCALAPPDATA%\vermar\svgl`. Se muestra la variante que
contrasta con tu tema. Necesita internet la primera vez (y para logos que todavía no se vieron).

**Google Fonts** usa la misma cuadrícula. Baja el catálogo de `fonts.google.com/metadata/fonts`
(unas 1.900 familias, sin clave de API) la primera vez, guarda un resumen (~250 KB) en
`%LOCALAPPDATA%\vermar\google-fonts.json` y lo renueva cada 7 días. La vista previa de cada
ficha se pide cuando su fila se ve: Google da una fuente recortada con solo las letras del nombre (~5 KB), sus
contornos se pasan a SVG con el color de tu tema y quedan en `%LOCALAPPDATA%\vermar\google-fonts`.
El `<link>` y el `@import` llevan todos los estilos de la familia, igual que el código para
insertar de Google Fonts (`Roboto:ital,wght@0,100..900;1,100..900`). "Guardar en Descargas" baja
cada estilo como `.ttf` en `Descargas\<Familia>` y abre la carpeta.

**Elegir color** (como "Color Picker" de Raycast) cubre la pantalla con una lupa: 11 × 11
píxeles ampliados con el del centro marcado y su código abajo. Clic o Enter elige ese píxel,
lo copia en el formato elegido y lo guarda en el historial (`%LOCALAPPDATA%\vermar\colors.txt`,
hasta 50; los favoritos van ahí mismo con `*` adelante y, separados por tabuladores, la fecha en que se eligió y el nombre propio); un aviso abajo lo confirma.

Los formatos son HEX (`#FF8800`, en minúsculas o sin `#`), RGB y RGBA (con números o en %),
HSL, HSLA, HSVA, OKLCH, LCH y Display P3. El que copian Enter y Elegir color se elige en
Ajustes → Colores → "Formato al copiar" (`[colors] format = "oklch"` en `config.toml`);
HEX si no eligiste otro. Ahí también se elige si Enter copia o pega (`primary_action = "paste"`),
si el aviso dice el nombre del color (`show_name = true`) y cuántos nombres por grupo se
muestran (`names_per_group`, 0 para todos). Si es de lo que más usas, clic derecho en el ícono de la bandeja → Colores:
la lupa y tus favoritos y recientes, para copiarlos sin abrir Vermar. El nombre de cada color es el del color con nombre de CSS más
parecido, en español. Esc o clic derecho cancela; las flechas mueven el cursor
de a un píxel (con Shift, de a 10). Mientras eliges, la pantalla queda "congelada" en una
captura (unos 8 MB a 1080p, que se liberan al terminar). Para tenerlo a mano, dale un atajo en
Ajustes → Atajos y comandos.

**Zoom** no pide iniciar sesión en Vermar: entra directo en la app de Zoom si está instalada y, si no,
abre la página de Zoom en el navegador. Empezar, programar y ver las próximas reuniones usan la
sesión que tengas en el navegador. "Guardar una reunión" le pone nombre a una que se repite, para
entrar escribiéndolo; quedan cifradas en `%APPDATA%\vermar\zoom.bin`, porque los enlaces llevan el código.

**Traducir** usa el traductor gratuito de Google, el mismo que usa la extensión de Raycast: no
pide clave, pero no es un servicio oficial y podría dejar de funcionar si Google lo cambia. El
texto se envía a Google (necesita internet; sin conexión, lo avisa). Consulta cuando dejas de
escribir un cuarto de segundo (lo pegado, enseguida), en un hilo aparte, así no se traba el launcher.
- **Traducir** (`tr`): la traducción, la de vuelta y, debajo, cómo se pronuncia. Arriba a la
  derecha (`Ctrl+P`) se elige si va solo al idioma principal o también al secundario.
- **Traducción rápida**: el texto a varios idiomas a la vez, uno por fila.
- **Traducir en formulario**: para textos largos (hasta 5.000 caracteres), con el idioma de
  origen y de destino.
- **Traducir y copiar / pegar / ver**: traducen lo que tengas seleccionado en cualquier
  programa sin abrir Vermar; "ver" lo muestra en un aviso abajo en la pantalla.
- En `Ctrl+K`: Escuchar (`Ctrl+T`), Abrir en Google Traductor (`Alt+Enter`) y Ver texto completo
  (`Ctrl+F`).
- En Ajustes → Traducir: el idioma principal y el secundario, si Enter copia o pega, y los
  idiomas de la Traducción rápida (`[translate]` en `config.toml`).

**Cerrar procesos** en detalle:
- **Cerrar** (Enter) es como la ✕ de la ventana: la app puede preguntar si guardar. Si no tiene
  ventanas, avisa y sugiere forzar el cierre.
- **Forzar cierre** (`Ctrl+Enter`) pide repetirlo para confirmar, porque lo que no se guardó se
  pierde.
- La lista se actualiza sola cada 1,5 s mientras está abierta, sin perder la fila seleccionada.
  La memoria es la del Administrador de tareas (privada) y la CPU, la del último intervalo.
- Solo muestra los procesos de tu sesión, sin los de Windows que no se deben cerrar (`csrss`,
  `dwm`, `svchost`…). Las apps que corren como administrador no se pueden forzar sin serlo:
  Vermar lo avisa.
- **Snippets y emoji**: pegar o solo copiar.

**Pegar** copia el texto, devuelve el foco a la ventana que tenías activa antes de abrir
Vermar y simula `Ctrl+V`. Si esa ventana ya no existe, el texto queda en el portapapeles.

### Herramientas y Tienda

Como en Raycast, hay dos clases de herramientas (todas vienen dentro del programa):

- **Incluidas**: Aplicaciones, Calculadora, Sistema, Búsqueda web, Portapapeles, Buscar
  archivos, Snippets, Emoji, Scripts, Ventanas, Configuración de Windows y Notas. Son parte de
  la app: no están en la Tienda y se **prenden o se apagan** con el interruptor de su página en
  Ajustes. Las aplicaciones no se pueden apagar.
- **De la Tienda**: Spotify, SVG Logos, Google Fonts, Colores, Cerrar procesos, Proyectos
  y Traducir (en Raycast son extensiones). Se **instalan o desinstalan** en la Tienda, y en
  Ajustes solo aparecen las instaladas; ahí el menú ⋯ tiene "Ver en la Tienda" y "Desinstalar".

Apagar o desinstalar una herramienta la detiene al instante: sus resultados y comandos
desaparecen y deja de trabajar en segundo plano (el portapapeles deja de guardar lo que copias,
el índice de archivos se suelta de la memoria). Se guarda en `config.toml`:
`disabled_tools = ["spotify", "svgl"]`. En la bienvenida, cada una se apaga con un clic.

La **Tienda** se abre con `tienda ` (o `store `, o buscando "Tienda"):

- **Filtro** arriba a la derecha (o `Ctrl+P`): "Todas", "Instaladas" o una categoría
  (Productividad, Sistema, Desarrollo, Diseño, Multimedia, Internet).
- **Enter** abre la página de detalle: qué hace y sus comandos con el prefijo que usan. Ahí
  **Enter instala o desinstala**; `Esc` o la flecha vuelven a la lista. Desde la lista también:
  `Ctrl+K` → Instalar / Desinstalar.

**Extensiones de Raycast.** Debajo de las de Vermar están las de Raycast que sirven en Windows
(hace falta [Node.js](https://nodejs.org)). Al instalar una, sus comandos salen en la búsqueda
(también por el nombre de la extensión) y su página aparece en Ajustes, en **Extensiones**.
Van de la más a la menos descargada en Raycast; los números se actualizan una vez al día (los
publica una tarea del fork, `vermar-descargas.yml`; sin ella valen los del catálogo, que se genera
con `node scripts/sync-raycast-catalog.js`). No se pueden instalar:

- **«Ya la tienes en Vermar»**: las que hacen lo mismo que una de Vermar que tienes instalada
  (Spotify Player, Color Picker, Google Translate, Google Fonts, Svgl, Kill Process y Visual
  Studio Code). Si desinstalas la de Vermar, la de Raycast se puede instalar.
- **«Todavía no compatible»**: las que inician sesión a través de los servidores de Raycast
  (Zoom, Asana, GitHub Copilot…) o de un modo que el servicio no permite desde Vermar.

Muchas inician sesión en un servicio (Google Calendar, Gmail, Microsoft Teams, Mastodon…). En
casi todas hay que crear una app propia en ese servicio: la página de la extensión en Ajustes
dice dónde y qué datos copiar, y tiene el botón **Conectar**. La sesión y las claves se guardan cifradas en tu equipo. La lista
de servicios está en `bridge/src/logins.json`.

Algunas (Ruler, por ejemplo) tienen una parte en Rust: Vermar baja el programa ya compilado y, si
no está publicado, lo compila en tu equipo (entonces hace falta [Rust](https://rustup.rs)).

### Spotify

Como "Spotify Player" de Raycast. Lo básico no pide cuenta ni clave: usa el control multimedia de
Windows (el de la ventanita del volumen) **dirigido solo a la sesión de Spotify**, así no pausa
un video del navegador. Funciona con la app de escritorio (la del sitio de Spotify o la de la
Tienda).

Cada comando abre su propia vista, con flecha para volver:

- **Ahora suena** (`sp `): la portada, los datos de la canción, si te gusta, en cuáles de tus
  playlists está y los controles. Se actualiza sola. Al escribir ahí se busca en Spotify;
  `vol 40` pone el volumen de Spotify (el de su barra, no el de Windows; pide cuenta Premium).
- **Buscar** y **Tu biblioteca**: con filtros arriba (canciones, artistas, álbumes…). Los
  artistas, álbumes y podcasts se ven en cuadrícula, con su portada. `Ctrl+Shift+A` abre lo
  elegido: las canciones de un álbum o una playlist, los álbumes de un artista, los episodios de un
  podcast o el álbum de una canción. Una canción de ahí sigue con las demás al terminar, y la
  flecha te devuelve a donde estabas. En un artista, `Ctrl+Y` muestra sus canciones populares; en
  un álbum, `Ctrl+Shift+S` lo guarda en tu biblioteca. Con la barra vacía, Buscar muestra tus
  búsquedas recientes.
- **Solo reproducir**: escribes algo y Enter pone la primera canción que sale.
- **Empezar DJ**: abre el DJ de Spotify y lo pone a sonar (si Spotify no lo permite, queda abierto).
- **Cola de reproducción**: lo que suena y lo que viene. Enter en una canción salta hasta ella sin
  perder el resto de la cola.
- **Letra**: marca el renglón que va y sigue la canción; Enter salta a ese momento. Si mueves la
  selección deja de seguirla (`Ctrl+Shift+A` la vuelve a seguir). Si la letra no trae
  los tiempos, sale entera para leerla. Viene de LRCLIB, sin cuenta.
- **Elegir dispositivo**: Enter pasa la música a otro.
- **Agregar a una playlist**: con un visto en las que ya tienen la canción; Enter la agrega, y si
  ya está solo te avisa. **Quitar de una playlist** muestra solo las que la tienen.

También hay comandos para reproducir o pausar, siguiente, anterior, aleatorio, repetir, volumen,
me gusta, copiar el código para insertar la canción en una página… (dales un atajo en Ajustes →
Atajos y comandos).

Si es de lo que más usas, clic derecho en el ícono junto al reloj → Spotify: lo que suena y sus controles, sin abrir Vermar.

En Ajustes → Spotify se elige si Vermar se cierra al usar una acción, si la búsqueda es solo de
música, qué sale primero al buscar y con qué filtro abre Tu biblioteca.

Buscar, la biblioteca, la cola, los dispositivos, las playlists y "me gusta" necesitan conectar tu
cuenta en Ajustes → Spotify. Reproducir algo de una lista, la cola y los dispositivos son solo para
Premium (así lo pide Spotify). Las carátulas quedan en `%LOCALAPPDATA%\vermar\spotify`.

### Notas

Como Raycast Notes: una ventana flotante (siempre encima, se puede cambiar) para apuntar cosas
rápido. Ábrela con los comandos **Notas** (la última nota; si ya está al frente, la cierra),
**Nueva nota** o **Buscar notas**. Dales un atajo en Ajustes → Atajos y comandos para
tenerlas a un atajo de distancia.

- **Formato mientras escribes**: `# `, `## `, `### ` títulos; `- ` lista; `1. ` lista numerada;
  `[] ` tarea; `> ` cita; ```` ``` ```` bloque de código; `---` separador. El renglón donde está el
  cursor muestra su Markdown (`**negrita**`); los demás se ven con formato.
- **Atajos**: `Ctrl+B` negrita, `Ctrl+I` cursiva, `Ctrl+U` subrayado, `Ctrl+Shift+S` tachado,
  `Ctrl+E` código, `Ctrl+L` enlace (usa la URL copiada si hay), `Ctrl+Enter` abre el enlace del
  renglón, `Ctrl+1/2/3` títulos, `Ctrl+0` texto normal, `Ctrl+Shift+7/8/9` listas, `Ctrl+Shift+Q`
  cita, `Ctrl+Shift+E` bloque de código, `Tab`/`Shift+Tab` sangría de listas. `Ctrl+A` dos veces
  selecciona toda la nota (para copiarla o borrarla).
- **Barra de formato**: el botón `T` abajo a la derecha (o `Ctrl+Shift+T`) muestra los botones de
  títulos, estilos, enlace, imagen, código, cita y listas.
- **Imágenes**: pega una captura o una imagen copiada con `Ctrl+V`, o archivos de imagen copiados
  en el Explorador, o elige una con el botón de imagen. Se guardan en `notes\assets\`. Las de
  internet (`![](https://…)`) se bajan una vez a `%LOCALAPPDATA%\vermar\notes-images`.
- **`Ctrl+P`**: buscar y abrir notas (fijadas primero, luego las más recientes). `Ctrl+Shift+P`
  fija y `Ctrl+Shift+D` borra (pide repetirlo).
- **`Ctrl+K`**: copiar la nota (Markdown o texto), nueva, duplicar, fijar, abrir enlace, barra de
  formato, siempre encima, ajustar el alto, abrir la carpeta y borrar.
- `Ctrl+N` nota nueva, `Esc` cierra (el foco vuelve a donde estabas).
- La ventana crece con la nota hasta el 80 % de la pantalla; si cambias el alto a mano, se queda
  así (Ctrl+K → "Ajustar el alto a la nota" lo devuelve). Se arrastra por la barra de arriba y
  recuerda dónde la dejaste.

Las notas son archivos Markdown en `%APPDATA%\vermar\notes\` (puedes abrirlas con cualquier
editor); se guardan solas un momento después de cada cambio. Borrar una nota la mueve a
`notes\papelera\`. Una nota vacía no se guarda.

### Scripts propios

Cada archivo `.ps1`, `.bat`, `.cmd` o `.py` de `%APPDATA%\vermar\scripts` aparece como un
comando (búscalo por su título). La carpeta se lee cada vez que abres Vermar: los scripts
nuevos o editados aparecen sin reiniciar. Ábrela con el comando **Carpeta de scripts** o desde
el ícono de la bandeja. La primera vez trae tres ejemplos:

| Script | Qué hace |
|---|---|
| `copiar-fecha.ps1` | Copia la fecha y hora (`2026-11-16 14:05`) |
| `agregar-nota.ps1` | `nota comprar pan` agrega esa línea a `Documentos\notas.txt` |
| `ver-mi-ip.bat` | Abre una consola con `ipconfig` |

Los datos del script van en comentarios al inicio (todos opcionales):

```powershell
# @vermar.title Agregar nota                  (si falta: el nombre del archivo)
# @vermar.description Guarda una línea en notas.txt
# @vermar.keyword nota                        (para llamarlo con argumento: "nota texto")
# @vermar.keywords apuntes recordatorio       (palabras extra para buscarlo)
# @vermar.argument Texto de la nota           (si lo pide; llega como primer argumento)
# @vermar.mode silent                         (silent, terminal o copy)
```

En `.bat`/`.cmd` usa `:: @vermar.title ...`; en `.py`, `# @vermar.title ...`.

| Modo | Qué pasa |
|---|---|
| `silent` (por defecto) | Corre sin ventana. Si termina con error, avisa con una notificación |
| `terminal` | Abre una consola. En `.ps1` queda abierta; en `.bat` termina con `pause`, en `.py` con `input()` |
| `copy` | Corre sin ventana y copia al portapapeles lo que imprime (avisa con una notificación) |

Si un script pide argumento y presionas Enter sin escribirlo, Vermar deja escrita su palabra
clave para que lo agregues. Con `Ctrl+K`: editar el script (Bloc de notas) o mostrarlo en la carpeta.

## Compilar

Requisitos: Windows 10/11, [Rust](https://rustup.rs) (toolchain MSVC estable) y las
*Visual Studio Build Tools* con la carga de trabajo "Desarrollo para el escritorio con C++".

```bash
cargo build --release
```

El ejecutable queda en `target\release\vermar.exe`. Para correr las pruebas:

```bash
cargo test --workspace
```

Para armar el instalador que se comparte (necesita [Inno Setup 6](https://jrsoftware.org/isinfo.php)
y [Node.js](https://nodejs.org)):

```powershell
powershell -ExecutionPolicy Bypass -File scripts\make-installer.ps1
```

Queda en `target\installer\Vermar-Setup-<versión>.exe`. La versión sale de `Cargo.toml`.

## Instalar

Baja `Vermar-Setup-<versión>.exe` desde
[Releases](https://github.com/ver0nica1/vermar/releases/latest) y ábrelo. Instala solo para tu
usuario, sin permisos de administrador:

- copia Vermar a `%LOCALAPPDATA%\Programs\Vermar`;
- crea el acceso directo en el menú Inicio;
- lo registra en **Configuración → Aplicaciones → Aplicaciones instaladas**.

Vermar arranca al iniciar sesión; se apaga en Ajustes.

Las versiones nuevas llegan solas (desde la 0.3.0): una vez al día Vermar mira en GitHub si hay
una, la baja, comprueba su huella SHA-256 y la instala cuando llevas 2 minutos sin usar el PC (si
pasa un día sin poder, le bastan 20 segundos). Tu configuración no se toca. Se apaga en
**Ajustes → General**, y en **Acerca de** puedes buscarlas tú. También puedes abrir el instalador
nuevo a mano.

Para desinstalar, usa "Aplicaciones instaladas": al final pregunta si también quieres borrar tu
configuración, notas, scripts e historial.

Si estás cambiando el código, `scripts\install.ps1` instala directamente lo que compilaste.

### Bandeja del sistema

Vermar pone un ícono junto al reloj. En Windows 11 los íconos nuevos quedan ocultos detrás
de la flecha `^`; arrástralo a la barra si quieres verlo siempre.

- **Clic**: abre Vermar.
- **Clic derecho**: un menú corto con las tres herramientas que más usas, Carpeta de scripts,
  Ajustes… y Salir. Spotify y Colores se usan ahí mismo, en un submenú; las demás se abren en
  Vermar. Cuenta más lo que usas ahora que lo de hace semanas, y al principio salen
  Portapapeles, Notas y Emoji. También se maneja con las flechas, Enter y Esc (la flecha
  izquierda vuelve del submenú).

Los mismos comandos existen en la barra: escribe `ajustes`, `inicio con windows` o `salir`.

## Configuración inicial

La primera vez que abres Vermar aparece una bienvenida de cinco pasos: el saludo y el idioma,
la apariencia (como Windows, clara u oscura) con sus temas, qué herramientas quieres, tu cuenta
de Spotify (opcional) y, al final, el atajo para abrirlo con unos ejemplos. La ventana lleva los colores del logo;
a la derecha se ve Vermar con el tema y lo demás que vas eligiendo, y todo se aplica al momento. Con el teclado, `Enter` sigue y `←` vuelve.
Para verla de nuevo: menú de Vermar (las tres líneas, abajo a la izquierda) → **Configuración
inicial**.

## Ajustes

Presiona `Ctrl+,` en el launcher (o usa su menú de tres líneas), escribe `ajustes`, elige
**Ajustes…** en el ícono de la bandeja o ejecuta `vermar.exe --settings` (abre la ventana de
la copia que ya está corriendo). La ventana se crea al abrirla y se destruye al cerrarla:
mientras no la usas no ocupa memoria. Tiene un tamaño fijo, que crece con el tamaño de la
interfaz.

El menú lateral tiene **arriba lo de Vermar** (General, Apariencia, Atajos y comandos), **en el
medio todas las herramientas** y **al final Acerca de**. La página de cada herramienta empieza
con una franja: el ícono, el nombre, qué hace y el interruptor para prenderla o apagarla (en las
de la Tienda, el menú ⋯ para verla en la Tienda o desinstalarla). Debajo van sus ajustes propios
y sus comandos, con alias y atajo. Después de las herramientas están las **Extensiones** de
Raycast instaladas, cada una con sus opciones y sus comandos. Las contraseñas de sus opciones se
guardan cifradas con la protección de Windows. Si a un comando le falta una opción obligatoria,
al abrirlo se muestra esa página.

En las listas, lo que se puede hacer con cada fila sale al pasar el mouse por ella: agregar un
alias o un atajo, editar, quitar o borrar. El menú ⋯ de una lista de comandos los activa o
desactiva todos.

Los cambios se guardan en silencio y se ven al instante, también en el launcher si lo tienes
abierto (hacer clic en Ajustes no lo cierra): el tema cambia con un fundido corto y el tamaño
de la interfaz crece o se achica de a poco, siempre centrado. Solo aparece un aviso si algo no
se pudo guardar.

| Sección | Qué se ajusta |
|---|---|
| **General** | Abrir al iniciar sesión, ícono en la bandeja, actualizaciones automáticas, idioma y atajo global (haz clic en el campo y presiona la combinación; **Restaurar** vuelve a `Alt+\|`) |
| **Apariencia** | Automático (el modo de Windows), claro u oscuro, con Vermar en miniatura; un tema de color para cada modo; tamaño de la interfaz (pequeño, mediano, grande) y modo de ventana (compacto o expandido) |
| **Atajos y comandos** | Cada comando y script: activo o no, alias y atajo |
| **Aplicaciones** | Cada app con su ícono: alias, atajo propio y si aparece en la búsqueda. Carpetas de apps portables (.exe) y **Actualizar** |
| **Calculadora** | La moneda base, y ejemplos de lo que se puede escribir |
| **Búsqueda web** | Los buscadores con su prefijo: agregar, editar y borrar. En la dirección, `{q}` es lo que se busca |
| **Portapapeles** | Guardar historial, cuántos elementos y apps a ignorar |
| **Buscar archivos** | Activarla, carpetas extra, nombres de carpetas a ignorar, **Reconstruir** el índice y su estado |
| **Snippets** | Crear, editar y borrar snippets |
| **Scripts propios** | La carpeta de scripts |
| **Acerca de** | Versión, **Buscar actualizaciones** y memoria en uso |

Arriba a la izquierda hay un buscador de ajustes. Cada cambio se valida antes de guardarse:
el atajo necesita Ctrl, Alt o Win (salvo F1–F24), no puede chocar con el principal ni con el de
otro resultado y debe estar libre (si otra app lo usa, se avisa). Los alias no se repiten.

- **Alias**: escribir exactamente el alias pone ese resultado primero (`code` → Visual Studio Code).
- **Atajo por resultado**: abre la app o ejecuta el comando desde cualquier lado, sin abrir el
  launcher. Para quitarlo, la ✕ junto al campo (o Retroceso mientras se graba).
- **Ocultar / desactivar**: el resultado no aparece en la búsqueda ni en la pantalla inicial.

### Temas

Vienen 23 temas, 13 oscuros y 10 claros: Vermar Oscuro y Claro, Grafito, Medianoche, Bosque,
Papel, Niebla, Catppuccin (Mocha y Latte), Dracula, Nord (y Nord Claro), Tokyo Night (y Day),
Gruvbox, Rosé Pine (y Dawn), Solarized, One Dark y GitHub. En config.toml, `theme_dark` y
`theme_light` dicen cuál usar en cada modo, y `theme` (`"system"`, `"light"` o `"dark"`) cuál
de los dos va ahora.

Los temas son datos: están en [`crates/vermar-app/themes.toml`](../crates/vermar-app/themes.toml).
Para agregar uno, crea un `.toml` con el mismo formato en `%APPDATA%\vermar\themes` (Ajustes →
General → Temas propios → **Abrir carpeta**) y vuelve a abrir Ajustes:

```toml
[[theme]]
id = "mi-tema"
name = "Mi tema"
dark = true
background = "#1e1e2e"       # fondo
selection = "#313244"        # fila seleccionada
text = "#cdd6f4"             # texto
text_secondary = "#9399b2"   # texto secundario
accent = "#cba6f7"           # acento (interruptores, foco)
border = "#313244"           # líneas y bordes
shadow = "#00000040"         # sombra (opcional)
danger = "#dc2626"           # errores (opcional)
```

Los colores van como `#RRGGBB` o `#RRGGBBAA`. Un tema con el `id` de uno de fábrica lo
reemplaza; si un color está mal escrito, el tema se salta y Ajustes lo avisa.

## Configuración

Al primer arranque se crea `%APPDATA%\vermar\config.toml`. Es la única fuente de verdad: la
ventana de ajustes lo lee y lo escribe (sin borrar tus comentarios), y si lo editas a mano los
cambios se aplican solos al guardar, sin reiniciar. Si el archivo queda con un error, Vermar
sigue con la configuración anterior y lo avisa.

Los ajustes por resultado (ocultos, alias, atajos) se guardan en la tabla `[items]`, con la
clave de cada resultado:

```toml
[items]
"apps:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App" = { alias = "calc", hotkey = "Ctrl+Alt+C" }
"system:5" = { hidden = true }   # Vaciar papelera, desactivado
```

```toml
# Atajo global. "Win" = la tecla Windows sola. Otros: "Alt+|", "Alt+Space", "Ctrl+Shift+Space"
hotkey = "Win"

# Moneda destino cuando escribes "100 usd" sin indicar a cuál convertir ("system" = la de tu país en Windows)
base_currency = "system"

# Opacidad de la ventana: 1.0 = opaca, 0.98 = ligeramente transparente (por defecto)
opacity = 0.98

# Buscadores web: escribe "<prefijo> <texto>"
[web_search]
g = { name = "Google", url = "https://www.google.com/search?q={q}" }
yt = { name = "YouTube", url = "https://www.youtube.com/results?search_query={q}" }
```

Secciones de las funciones nuevas (si faltan en tu `config.toml`, se usan estos valores):

```toml
[clipboard]
enabled = true        # false: no se escucha ni se guarda nada
max_items = 200

[files]
enabled = true
folders = ['D:\Proyectos']   # además de Escritorio, Documentos, Descargas, Imágenes, Música, Videos y OneDrive
max_files = 300000            # tope del índice (cuida la RAM)

[snippets]
gracias = "¡Muchas gracias por tu ayuda!"
hoy = "{fecha}"                 # {fecha} → 16/11/2026, {hora} → 14:05
firma = "Saludos,\nAna"         # \n = salto de renglón
```

**El atajo**: los símbolos (como `|`) se traducen a la tecla física según tu distribución de
teclado, así que `Alt+|` funciona en teclado latinoamericano. Si otra app ya usa el atajo,
Vermar se abre mostrando el error abajo a la izquierda; cambia `hotkey` y reinícialo.
Con `hotkey = "Win"` cuenta solo presionar y soltar la tecla Windows sin otra tecla: Win+E,
Win+D, etc. siguen siendo de Windows. (Con una app abierta como administrador en primer plano,
Windows no le pasa el teclado a Vermar y se abre el menú Inicio.)

Otros archivos:

| Archivo | Contenido |
|---|---|
| `%APPDATA%\vermar\usage.toml` | Usos y fecha del último uso de cada resultado: ranking y "Sugerencias" (se puede borrar) |
| `%LOCALAPPDATA%\vermar\rates.json` | Caché de tasas de cambio (se renueva cada 12 h) |
| `%LOCALAPPDATA%\vermar\clipboard\` | Historial del portapapeles: `history.json` (textos) y un `.dib` por imagen (máx. 10) |
| `%APPDATA%\vermar\scripts\` | Tus scripts |
| `%LOCALAPPDATA%\vermar\icons\` | Caché de íconos ya procesados, en PNG, uno por tamaño de pantalla (~1 KB cada uno; se puede borrar) |

## Interfaz

- **Íconos de apps y archivos**, nítidos a cualquier escala de pantalla:
  - Se dibujan a 22 px lógicos, que a 125 % son 28 px reales. Cada ícono se prepara a ese
    tamaño exacto, así se copia píxel a píxel sin estirarse.
  - Se le piden a Windows grandes (64 px × la escala, con `IShellItemImageFactory`) y se
    reducen con un filtro de promedio de área, con alfa premultiplicado (sin halos).
  - Las apps de la Tienda (UWP/MSIX) usan el logo de su paquete: se lee `AppxManifest.xml` y se
    elige la variante sin placa (`altform-unplated`, o `lightunplated` con tema claro) del
    tamaño más cercano. Si no hay, se usa el ícono del shell.
  - Ya procesados se guardan en la caché como PNG. Un hilo aparte los extrae; la lista solo
    crea las filas visibles, así que solo se cargan los íconos que se ven.
  - Si no se puede extraer, la fila muestra un ícono genérico vectorial (nítido).
  - Los archivos comunes comparten el ícono de su tipo (todos los `.pdf` usan uno).
- **Íconos propios** (calculadora, comandos, web…): SVG en `crates/vermar-app/ui/icons`.
  Van dentro del `.exe`.
- **Logo**: la V azul en su cuadro redondeado azul noche, con su `.ico` para el programa y
  la bandeja (16 a 256 px; en los chicos la V va más grande para que se lea).
- **Animación y transparencia**: la ventana es "en capas" (`WS_EX_LAYERED`); la opacidad la
  aplica Windows al componer, sin redibujar. La sombra la pone el DWM. Al abrir, aparece ya
  al 45 % y llega a su opacidad en 60 ms; al cerrar, se desvanece en 50 ms.
- **Apertura rápida**: al cerrar, la ventana no se oculta de verdad sino que queda "guardada":
  creada y dibujada, invisible y dejando pasar los clics, y el foco vuelve a la ventana donde
  estabas. Abrirla otra vez es solo hacerla visible (mediana de 14 ms desde el atajo, contra
  ~28 ms ocultándola y mostrándola con Windows, que además la redibuja entera). Si alguna vez
  Windows no le da el foco, se muestra de la forma normal.
- No hay desenfoque del fondo (el efecto acrílico de Raycast): con el renderizador por
  software que usamos para gastar poca RAM, Windows trataría toda la ventana como
  transparente. Por eso la transparencia es uniforme y muy leve.

## Permisos

Vermar no necesita permisos de administrador. Notas:

- **Atajo global** (`RegisterHotKey`): disponible para cualquier app de usuario.
- **Comandos del sistema**: bloquear, suspender, apagar y reiniciar usan privilegios que tu
  usuario ya tiene. Vaciar la papelera muestra la confirmación de Windows.
- **Ejecutar como administrador** (Ctrl+K sobre una app): muestra el aviso UAC normal de Windows.
- **Monedas**: es la única función que usa internet (descarga tasas de `open.er-api.com`).
- **Portapapeles**: Vermar guarda en disco, sin cifrar, lo que copias (como el historial
  Win+V de Windows). No guarda lo que los gestores de contraseñas (KeePass, Bitwarden,
  1Password…) marcan como privado, ni textos de más de ~256 000 caracteres ni imágenes de
  más de 40 MB. Para desactivarlo: `[clipboard] enabled = false`.
- **Pegar** usa `SendInput` para simular `Ctrl+V`. Windows no deja enviar teclas a apps que
  corren como administrador desde una app normal: en esas, el texto queda copiado y lo pegas tú.
- **Scripts**: Vermar solo ejecuta un script cuando lo eliges. Los `.ps1` corren con
  `-ExecutionPolicy Bypass` (son tus archivos, en tu carpeta); revisa lo que pongas ahí.
- **Inicio con Windows**: es un valor en `HKCU\...\CurrentVersion\Run`, el mismo que muestra
  el Administrador de tareas en "Aplicaciones de arranque".
- **Archivos**: el índice vive solo en memoria y no sale de tu equipo. Se salta carpetas ocultas
  y de sistema, `node_modules`, `target`, `venv` y similares.

## Estructura

```
crates/
  vermar-core/    trait Provider, tipos de resultado, búsqueda difusa
  vermar-app/     el ejecutable: ventana Slint, atajo, motor y ranking por uso
  vermar-apps/    apps del menú Inicio (clásicas y de la Store)
  vermar-calc/    calculadora, unidades y monedas
  vermar-system/  bloquear, suspender, apagar, reiniciar, cerrar sesión, papelera
  vermar-web/     búsqueda web con prefijos y apertura de URLs
  vermar-clipboard/  historial del portapapeles (texto e imágenes)
  vermar-files/   índice y búsqueda de archivos
  vermar-processes/ lista de procesos (memoria, CPU) y cerrarlos
  vermar-translate/ traducir con Google mientras escribes
  vermar-editors/ proyectos recientes de VS Code y parecidos
  vermar-colors/  elegir colores de la pantalla e historial
  vermar-svgl/    logos de svgl.app
  vermar-fonts/   fuentes de Google Fonts con vista previa
  vermar-notes/   notas: guardado, bloques de Markdown e imágenes
  vermar-media/   Spotify: lo que suena, controles y búsqueda
  vermar-snippets/   snippets y selector de emoji
  vermar-scripts/ comandos propios con scripts
```

Cada función es un *proveedor* que implementa `vermar_core::Provider`. Para agregar una
función nueva: crea una crate en `crates/`, implementa el trait y agrégala en
`crates/vermar-app/src/main.rs`.
