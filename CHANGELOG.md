# Cambios

## 2.0.6

- Subir datos: las dos ventanas escondidas ya no están una encima de la otra; cada una tiene su sitio fuera de la pantalla.

## 2.0.5

- Subir datos: la cuenta que recibe se quedaba con **su propia ficha abierta** (el cartel sale encima de su Keko y un clic de más la abría) y así ya no le salían más carteles. Ahora espera un poco tras aceptar y, si la ficha está abierta, la cierra.

## 2.0.4

- Subir datos: la cuenta que recibe da **un solo clic** al aceptar y espera a que se cierre el cartel. Antes seguía clicando en el mismo sitio y, tras el primer dato, ya no le llegaban más carteles. Si se le queda abierta una ficha, la cierra.
- Al empezar, cada dato vuelve siempre a su espera (Beso 3100, Flor 4900, Cóctel 8800).
- La espera ya no sube cuando el problema es que el cartel no llega (solo cuando de verdad va lento).
- Si el cartel no llega, guarda una captura de lo que ve esa cuenta (subir-recibe.png en la carpeta de datos).

## 2.0.3

- Subir datos: la cuenta que recibe ya no se queda parada después del primer dato. Las dos cuentas escondidas siguen «despiertas» y con el juego moviéndose aunque no se vean.
- Si a la que recibe no le sale el cartel de aceptar, lo explica en el registro y, a la tercera, le recarga el juego sola.
- Arreglado el aviso «No se pudo abrir: ... already exists» al empezar.

## 2.0.2

- **Vuelve «Subir datos»**, con todo lo de la 1.9.4: dos cuentas guardadas en segundo plano (la de la baldosa blanca envía y la de la roja acepta), sin ventanas a la vista y siguiendo aunque apagues las pantallas.
  - Siempre entra por Islas → Favoritas → tu isla → tu área. Si el área tiene contraseña la escribe sola (se guarda cifrada).
  - Encuentra solo la baldosa roja y la blanca y las recuerda por área.
  - Espera de cada dato: Beso 3100 ms, Flor 4900, Cóctel 8800. Si se cuelga «Enviado a», cancela, vuelve a enviar y sube un poco la espera; cuando va bien, vuelve poco a poco a tu valor.
  - Si se va la conexión o hay mantenimiento, vuelve a entrar e ir a la isla. Si sale un CAPTCHA te trae esa ventana para que lo resuelvas.
- Mientras una cuenta está subiendo datos no se puede abrir el juego con ella.

## 2.0.1

- **El launcher descansa de verdad cuando no lo ves**: escondido, minimizado o en la bandeja, el fondo animado se para y WebView2 deja de dibujar y baja su memoria. Al volver sigue igual que lo dejaste. El juego no se para nunca.
- Al cambiar el tamaño de la ventana el tamaño se guarda una sola vez al soltar, no decenas de veces por segundo.

## 2.0.0

- **Launcher nuevo por dentro, hecho en Rust.** Se ve y funciona igual, pero ya no lleva un Chrome entero dentro (Electron): usa el navegador de Windows (WebView2), que ya está en el PC.
  - **Mucho más ligero**: el instalador y la carpeta del programa ocupan una fracción de lo de antes, arranca antes y gasta menos memoria con el launcher abierto.
  - **El autoclick va dentro del launcher**: ya no abre PowerShell por detrás. Mismas teclas y mismo intervalo.
  - **El ping se mide directamente** (sin abrir ping.exe cada vez).
- **Todo lo tuyo se conserva**: perfiles, ajustes, Smart Bar, BB Hub, fondos y cuentas guardadas. La primera vez cada cuenta vuelve a entrar sola con su usuario y contraseña guardados.
- **Más seguro**: cada ventana del juego solo puede leer la contraseña de su propia cuenta.
- «Subir datos» no estaba en la 2.0.0 (vuelve en la 2.0.2).
- Al instalar la 2.0 se quita sola la versión anterior.

## 1.9.4

- **6 fondos nuevos con efectos** (Ajustes → Diseño):
  - **Grafito**: lluvia sobre el cristal, gotas que resbalan y luces de ciudad.
  - **Arena**: dunas al atardecer y arena al viento.
  - **Café**: vapor en espirales, granos de café flotando y luces cálidas.
  - **Miel**: panal, rayos de sol, polen y luciérnagas.
  - **Pink Lemonade**: burbujas, rodajas de limón y destellos de hielo.
  - **Candy Cotton**: nubes de algodón de azúcar, fideos de colores y brillos.
  El BB Hub y la pantalla de carga del juego también se pintan con el tema elegido.

## 1.9.3

- **Subir datos: la espera vuelve sola a su sitio.** Si por lag un envío se cuelga, la espera sube como siempre; ahora, cuando todo va bien otra vez (15 datos seguidos sin cuelgues), baja 100 ms cada vez hasta volver a su valor: el original (beso 3100, flor 4900, cóctel 8800) o el que hayas puesto tú a mano.
- **BB Hub rediseñado**: letra redondeada como la de BoomBang, la cabecera dice en qué pestaña estás, las opciones van en listas agrupadas con interruptores, y la pestaña activa y el botón principal tienen relieve de botón de juego.
- **BB Hub más simple: 5 pestañas** (Inicio, Smart Bar, Autoclick, Minijuegos y Ajustes) en vez de 9.
  - **Ajustes** junta lo útil de Cliente, Rendimiento y Vista: pantalla completa, recargar, borrar caché, límite de FPS, calidad fija, encaje y zoom, mostrar FPS, silenciar, siempre encima, burbujas de Discord, cómo abrir el Hub y modo streamer. Lo menos usado queda en «Otras opciones».
  - Las **herramientas de cada minijuego** (como el Screen Marker de Sendero Oculto) ahora salen dentro de **Minijuegos** al elegir el juego.
  - Quitados el **aviso de objetos** y las ayudas de **Simón Dice** y **Papa Caliente**; en Minijuegos queda Sendero Oculto con su Screen Marker.

## 1.9.2

- **Subir datos encuentra las baldosas en cualquier PC.** Con la escala de Windows al 125 %, 150 % o más (lo normal en portátiles y pantallas grandes), el launcher buscaba la baldosa roja y la blanca en el sitio equivocado y salía «No encuentro la baldosa roja». Ahora calcula bien la escala, y además acepta un poco más de variación de color.

## 1.9.1

- **Subir datos → «¿Cómo funciona?»** más corto y claro, en tres pasos con imágenes: tu isla en Favoritas con permisos para las dos cuentas, la baldosa roja (recibe) y la blanca (envía) del catálogo, y cómo se recupera solo si algo se cuelga, se va la conexión o hay mantenimiento.

## 1.9.0

- **Nuevo: Subir datos** (en el menú de la izquierda). Dos de tus perfiles suben **besos, cócteles o flores** solos y en segundo plano: no se abre ninguna ventana y todo se controla desde el launcher.
  - Eliges qué cuenta **envía** y cuál **recibe** entre tus perfiles con auto-login, sin volver a escribir usuario ni contraseña.
  - Escribes el nombre de la **isla** y del **área** (por ejemplo NoCap → King). El launcher siempre entra por **Islas → Favoritas**, comprueba que el título de la isla es el correcto y, si el área pide contraseña, la escribe él (se guarda cifrada).
  - Busca solo la **baldosa roja** y, pegada a ella, la **blanca**: la que recibe se pone en la roja y la que envía en la blanca. Si alguna vez no las encuentra, puedes poner sus posiciones a mano.
  - La que envía ficha a la otra con un clic en la sombra de los pies, pulsa el dato y espera la **espera entre datos** (mínimo 3100 ms, que es lo que aguanta el juego sin colgarse; se puede subir). La que recibe acepta el cartel en cuanto sale.
  - **Cada dato tiene su propia espera**, ya ajustada a lo que aguanta el juego: beso 3,1 s, flor 4,9 s y cóctel 8,8 s. Si uno se queda colgado, su espera sube 0,3 s sola y se guarda.
  - **«¿Cómo funciona?»** explica paso a paso qué preparar (auto-login, isla en Favoritas, permisos, baldosas roja y blanca), cómo trabaja, el ritmo de cada dato, qué puedes hacer mientras funciona y qué hacer si algo no va. Se abre sola la primera vez.
  - Si un envío se queda en «Enviado a», lo cancela y lo vuelve a enviar. Si el cartel lleva 2 minutos sin aceptarse, le da a la X.
  - **Funciona con las pantallas apagadas**: el juego se dibuja fuera de pantalla, sin depender del monitor, y Windows no suspende el launcher mientras sube datos.
  - Si se cae el juego, se va la conexión o hay mantenimiento, reconecta y vuelve al área. Si sale un CAPTCHA, abre una ventana con esa cuenta para que lo resuelvas y, al entrar al juego, vuelve sola a segundo plano.
  - Contador de datos, datos por minuto, cancelados, tiempo, estado de cada cuenta y registro en directo. El dato y el ritmo se cambian **sin parar**.
  - Mientras una cuenta sube datos, el launcher no deja abrir el juego con ella (se desconectarían las dos).
- **Adiós a los parpadeos negros: Calidad fija** (BB Hub → Ajustes, activada por defecto). BoomBang se baja la resolución él solo cuando cree que el PC va lento (con un tirón suelto o al minimizar) y luego la vuelve a subir poco a poco; cada cambio borra la imagen un instante y se ve negro. Ahora el launcher mantiene la mejor resolución y esos cambios ya no ocurren. Cambiar el tamaño de la ventana sigue funcionando igual. Si tu PC va muy justo, puedes desactivarla.
- **Gasta menos mientras juegas**:
  - Un juego **minimizado** ahora dibuja a 5 FPS en vez de 30. No se ve, así que no hace falta; la conexión y el juego siguen igual y, al volver a abrirlo, recupera sus FPS normales.
  - Nueva opción de **15 FPS** en el BB Hub para los juegos que tienes detrás (útil con muchas cuentas abiertas).
  - Subir datos dibuja a 12 FPS: le basta para leer la ficha y el cartel.

## 1.8.0

- **SRT con el nuevo móvil del juego**: el nombre se lee solo de la ficha de arriba a la derecha (el nombre grande de su cabecera). El móvil de abajo, las líneas del chat y los carteles de la sala ya no se leen nunca. Si no hay ficha abierta, SRT no envía nada.
- **Dos diseños nuevos para el launcher**: **Hojas al viento** (aldea al atardecer con tejados, hojas que vuelan con ráfagas y remolinos, y bocanadas de humo) y **Rayo nocturno** (luna roja gigante, nubes oscuras, rayos que iluminan el cielo, cuervos y plumas que caen).
- **El BB Hub se viste con el diseño del launcher**: si eliges Sakura, Halloween, Hojas al viento… el Hub cambia a esos colores (también en la ventana aparte).
- **Pantalla de carga** al abrir el juego: en vez de la ventana en negro, el fondo animado de tu diseño con «Cargando BoomBang…» hasta que la cuenta ha entrado y la sala ha terminado de aparecer (o el login, si no hay auto-login). Es muy ligera (15 imágenes por segundo y dibujada a menor tamaño) para no quitarle potencia al juego mientras carga.

## 1.7.0

- **Nuevo diseño del launcher: Mar de nubes**: un atardecer con nubes suaves en tres capas que se mueven despacio, el sol bajo detrás y pájaros de vez en cuando. Se elige en el selector de diseño.
- **Burbujas de chat de Discord (solo mensajes directos)**: actívalas en BB Hub → Cliente. Cuando alguien te escribe por privado aparece encima del juego una burbuja con **su foto de perfil** y el número de mensajes sin leer. Al pulsarla se abre solo esa conversación en una ventanita pequeña, sin abrir la app de Discord y sin servidores. × (o clic derecho) quita una burbuja; la burbuja de arriba lista todos tus chats. Se arrastran a donde quieras. Inicias sesión una vez (correo o QR del móvil); la sesión la guarda Discord, no el launcher.
- **Tu estado de Discord desde el chat del juego**: `:discord online`, `:discord afk` (No molestar) u `:discord offline` (Invisible). Se queda así «para siempre» hasta que lo cambies, y el comando no se envía al chat.
- **`:add usuario`** en el chat del juego envía una solicitud de amistad de Discord a ese usuario (por ejemplo, cuando alguien te dice «agrégame en Discord: xxx»). Te dice si se ha enviado o si Discord no lo encuentra. Tampoco se envía al chat.
- **Precio de objetos desde el chat**: escribe `:objeto donut` (también vale `:object`, `:objet` u `:obj`) en el chat del juego y se abre una ventanita con la imagen, la rareza (Rare, Muy rare, Casi único, Único o LTD) y el precio del catálogo de la web. El comando no se envía al chat: nadie lo ve. Si el precio es 0, lo pone su dueño. El launcher lee el catálogo entero en segundo plano al arrancar (unos segundos, una vez al día) y guarda una copia; las búsquedas son instantáneas. `:objeto actualizar` lo vuelve a leer al momento; cada lectura sustituye a la anterior, no se acumula.
- El registro de parpadeos (`parpadeos-log.txt`) se quita del launcher instalado: era solo para pruebas, y el archivo que dejó la 1.6.0 se borra solo.
- El aviso de nueva versión muestra siempre las novedades de esa versión (antes, durante unos minutos después de publicar, podía enseñar las de la anterior) y las palabras en **negrita** ya no salen con asteriscos.

## 1.6.0

- **SRT con cualquier nombre**: ahora también lee nombres hechos solo de símbolos («.-», «_», «!!», «★»…). Solo se lee el nombre grande de la cabecera de la ficha (nunca por coordenadas): los números grandes de fuera de la ficha, como la cuenta atrás del ring (10…0), ya no se confunden con el nombre.
- **Menos lag en eventos con mucha gente.** Nuevo **límite de FPS** (BB Hub → Rendimiento): 60 FPS con la ventana delante y 30 FPS con la ventana detrás o en otra cuenta, configurable (30, 60, 90, 120, 144 o sin límite). Antes el juego dibujaba hasta 240 FPS aunque no hiciera falta.
- Ya no hay efectos de desenfoque encima del juego (Smart Bar, barra de estado…): se recalculaban en cada fotograma.
- Una vez dentro del juego, el launcher deja de vigilar cada cambio de la sala para el login.
- El aviso de objetos solo trabaja cuando está activado y tiene objetos que vigilar.
- **Parpadeos negros**: quitados dos ajustes forzados de la tarjeta gráfica, y la escala del juego ya no «pelea» con el propio juego (antes, cuando el juego cambiaba el tamaño del escenario, podía verse un fotograma mal colocado).
- Cuando el propio juego cambia la resolución de su imagen (lo hace solo tras un tirón), se vuelve a dibujar al instante, sin esperar al límite de FPS: menos tiempo en negro.
- La etiqueta de arriba del BB Hub (antes siempre «Conectando…») ahora muestra el estado real: **Conectado · ping**, **Esperando login**, **Sin conexión** o **Juego cerrado**.
- Con un juego abierto, el launcher congela su fondo animado mientras no esté delante, y la ventana del BB Hub congela sus animaciones cuando no la estás usando: todo el PC queda para el juego.

## 1.5.0

- **Arreglado el auto-login**: una vez dentro del juego, el launcher ya no lee ningún campo de contraseña. Antes, si ponías la clave de intercambios, podía guardarla como si fuera tu contraseña y en la siguiente sesión no entraba. Ahora solo lee el login de verdad, y vuelve a leerlo únicamente si regresas a la pantalla de inicio de sesión.
- La ventana de la clave de intercambios ya no esconde la Smart Bar.
- Nuevo ajuste opcional **Animaciones siempre activas** (apagado por defecto): si Windows tiene desactivados los «Efectos de animación», el launcher se queda quieto y el juego puede no mostrar algunos efectos; con este ajuste se ven igual que en cualquier otro PC.
- Diagnóstico muestra si Windows tiene las animaciones desactivadas y si la aceleración gráfica está activa.
- **Borrar caché** en dos sitios, sin cerrar ninguna sesión: en los Ajustes del launcher (launcher + todas tus cuentas) y dentro del juego en el BB Hub → Cliente (esa cuenta, y recarga el juego).

## 1.4.0

- **Screen Marker de Sendero Oculto rehecho**: una sola barra dentro del juego (se arrastra desde ⋮⋮) con lápiz, marcas ✕ ✓ ? ◎, 5 colores, 3 grosores, deshacer y borrar.
- Cambio rápido **lápiz ⇄ ratón** con clic derecho o la tecla Espacio; en modo ratón, mantén Shift para dibujar mientras la pulsas. Ctrl+Z deshace.
- **Marcar zona** pone una liana (como las del juego) en vez de un círculo; su tamaño se elige con los botones de grosor.
- Se abre desde el BB Hub → Minijuegos → Sendero Oculto.

## 1.3.0

- Nueva pestaña **Avisos** en el BB Hub: suena un aviso suave cuando cae un objeto que le hayas enseñado, y el botón del juego parpadea en la barra de tareas si estás en otra ventana.
- Para enseñarle un objeto: **Aprender objeto** y clic en él dentro del juego. El launcher reconoce la imagen original del objeto dentro del juego, no los colores de la pantalla, así que la lluvia, la niebla o las sombras no le afectan. Sale con su miniatura para que veas qué ha aprendido.
- Opción **«también otros que caigan»** para avisar de cualquier objeto que el juego ponga en el mismo sitio.
- Volumen ajustable, con botón de prueba. Si tienes el juego silenciado, el aviso suena por el launcher.
- Solo avisa: no recoge nada, no hace clic y no mueve el ratón.

## 1.2.0

- Nueva pestaña **Autoclick** en el BB Hub: activarlo, la velocidad y las teclas, todo en un sitio.
- **Teclas del autoclick configurables**: elige qué tecla guarda la posición, cuál empieza y cuál para (F1–F12, letras, números, Insert, Inicio… o la rueda y los botones laterales del ratón).
- **Más potencia a 1 ms**: el modo máximo hace 8 clics por tanda en vez de 6.
- El intervalo del autoclick se ha movido de los Ajustes del launcher al BB Hub.

## 1.1.0

- Autoclick: nuevo ajuste **Intervalo del autoclick** en Ajustes (de 1 a 1000 ms). Si el PC se traba con el autoclick, súbelo (por ejemplo 30–100 ms).

## 1.0.0

Primera versión pública.

- Perfiles con sesión propia y auto-login (contraseñas cifradas con el sistema de Windows).
- Smart Bar configurable: botones de texto con `{user}`, botones de upper rápido para los 17 colores, ping real al servidor y atajos de teclado configurables.
- BB Hub: configuración de la Smart Bar, calibración guiada del upper, copia de configuración entre perfiles y ajustes de vista del cliente.
- Autoclick integrado (desactivado por defecto): F3 guarda la posición, F1 empieza y F2 para. Dentro de BoomBang los clics se envían directamente al juego sin mover el ratón.
- 7 diseños animados para el launcher: Galaxy Crystal, Aurora Boreal, Inferno, Océano, Sakura, Neon Retro y Halloween.
- Instalador para Windows (`BoomBang-Launcher-Setup.exe`): no hace falta instalar nada más.
- Actualizaciones automáticas desde GitHub: aviso con novedades y botón «Actualizar», sin perder perfiles ni ajustes.
