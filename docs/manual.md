# TECNO NAV · Manual de una página

Para el equipo interno de TECNOSOFTT (1 a 5 personas). Windows 10 y 11 de 64 bits.

**Qué es.** Un navegador liviano para Windows. Trae un escudo que bloquea anuncios y rastreadores, avisa antes de abrir sitios peligrosos, separa cada perfil con sus propias cookies y sesiones, y pone a dormir las pestañas que no usa para ahorrar memoria.

## Primer uso

1. **Pantalla de bienvenida.** Explica qué sale del equipo: la descarga de listas de bloqueo (no envía nada suyo) y el tráfico propio del motor WebView2 hacia Microsoft. SmartScreen (la consulta de reputación de Microsoft) viene apagado; actívelo solo si quiere. Puede cambiarlo después en Ajustes, Privacidad y escudo.
2. **Importar desde Brave o Chrome** (en la pestaña nueva, enlace "Importar"). Trae marcadores e historial; no cambia nada en el otro navegador. Las **contraseñas no se importan**: expórtelas en el otro navegador (Configuración, Contraseñas, Exportar). Las nuevas se guardan cuando usted inicia sesión en un sitio. Si no puede leer el historial, cierre Brave o Chrome y reintente.

## Atajos de teclado

| Acción | Atajo |
|---|---|
| Pestaña nueva / cerrar | Ctrl+T / Ctrl+W o Ctrl+F4 |
| Siguiente / anterior pestaña | Ctrl+Tab o Ctrl+Av Pág / Ctrl+Shift+Tab o Ctrl+Re Pág |
| Pestaña 1 a 8 / última | Ctrl+1 a Ctrl+8 / Ctrl+9 |
| Barra de direcciones | Ctrl+L, Alt+D o F6 |
| Recargar | Ctrl+R, F5 |
| Atrás / adelante | Alt+Izquierda / Alt+Derecha |
| Pantalla completa | F11 |
| Guardar marcador | Ctrl+D |
| Historial / marcadores / descargas / ajustes | Ctrl+H / Ctrl+Shift+O / Ctrl+J / Ctrl+, |
| Borrar datos de navegación | Ctrl+Shift+Supr |
| Buscar en la página | Ctrl+F (siguiente F3, anterior Shift+F3) |
| Acercar / alejar / tamaño normal | Ctrl++ / Ctrl+- / Ctrl+0 |
| Ventana nueva del perfil / reabrir pestaña cerrada | Ctrl+N / Ctrl+Shift+T |
| Ventana privada (no guarda historial, cookies ni datos de los sitios) | Ctrl+Shift+N |
| Ventana privada con Tor (además, los sitios no ven su IP; más lenta) | Alt+Shift+N |
| Oscurecer las páginas / solo este sitio | Alt+Shift+D / Alt+Shift+A |
| Ayuda y atajos | F1 |

## Escudo

- La barra muestra el contador de bloqueos. Clic en el escudo: bloqueos del sitio, pausa en ese sitio y **Permisos de este sitio** (cámara, micrófono, ubicación u otros que haya respondido; al quitar uno, el sitio vuelve a preguntar). Los sitios en pausa y todos los permisos se ven y se quitan en Ajustes, Privacidad y escudo.
- **«No seguro».** Junto a la dirección aparece esa señal si la página no usa conexión cifrada (en una red local, «Red local, sin cifrar»). No escriba contraseñas ahí.
- **Aviso de sitio peligroso.** Si un sitio está en las listas de malware o phishing, se detiene antes de cargar. Pulse "Volver a un lugar seguro". Solo si conoce el sitio y cree que es un error, "Continuar bajo mi riesgo": vale hasta que cierre el navegador. La pausa del escudo no desactiva este aviso.

## Perfiles

- **Perfil:** un TECNO NAV aparte, en su propia ventana, con cookies, sesiones, historial y marcadores propios (por ejemplo, Trabajo y Personal a la vez). Se elige con el selector de la barra (la barra muestra el nombre del perfil). Se crean, renombran y borran en Ajustes, Perfiles.
- Solo si en el equipo hay más de una persona con datos o alguna tiene clave, al abrir sale un selector para elegir quién navega; con una sola persona sin clave no lo verá. Tras varios intentos fallidos de clave el navegador hace esperar (hasta 60 segundos) antes del siguiente. No hay recuperación de una clave olvidada: avise a soporte antes de borrar nada.

## Historial, marcadores y ajustes

Historial (Ctrl+H) y marcadores (Ctrl+Shift+O) se consultan desde sus páginas. Con **Borrar datos de navegación** (Ctrl+Shift+Supr) elige qué borrar (historial y lista de descargas, caché, cookies) y de cuándo; es lo primero que se prueba si una página no carga bien.

- **Descargas** (Ctrl+J): abre el panel de descargas, con las últimas de esta sesión. La página **Descargas** (lista completa guardada, que se puede buscar, abrir, mostrar en su carpeta o quitar) se abre desde «Ver todas las descargas» del panel, desde el menú lateral de las páginas de TECNO NAV o desde los enlaces de la nueva pestaña. Se borra junto con el historial. En Ajustes, General, elige la carpeta y si TECNO NAV pregunta dónde guardar cada archivo.
- **Luna de la barra:** oscurece la ventana y las páginas a la vez. En Ajustes, General, se eligen por separado el tema de la ventana (claro, oscuro, como Windows) y «Oscurecer todas las páginas».
- **Avisos:** al dejar el ratón quieto sobre un botón de la barra aparece qué hace.
- **Navegador predeterminado:** en Ajustes, General, «Elegirlo en Windows» abre la configuración de Windows; el instalador ya registra TECNO NAV como navegador, sin administrador.
- **Ajustes:** también memoria (cuándo dormir y cerrar por dentro las pestañas), privacidad y perfiles. **Ayuda** (F1): atajos y qué hacer si una página se ve rota.

## Sus datos

Todo está en este equipo, en `%LOCALAPPDATA%\TecnoNav\` (una carpeta por persona dentro de `personas`; registro de personas en `personas.json`). No hay servidor ni sincronización.
- **Respaldar:** cierre TECNO NAV y copie esa carpeta.
- **Desinstalar:** cierre el navegador, borre el ejecutable y, si ya no quiere sus datos, la carpeta `TecnoNav`. La clave no cifra el disco: solo controla el acceso al abrir.

## Problemas comunes

| Síntoma | Qué hacer |
|---|---|
| Una página no carga o se ve rota | Clic en el escudo y pause el escudo en ese sitio; recargue. |
| Al abrir sale "TECNO NAV necesita el motor de páginas WebView2" | Falta el runtime de WebView2 (viene con Windows 11 y casi siempre con Windows 10). Instale "WebView2 Runtime Evergreen" desde el enlace del aviso y vuelva a abrir. |

## Soporte

TECNOSOFTT · https://tecnosoftt.com · WhatsApp 301 221 9782
