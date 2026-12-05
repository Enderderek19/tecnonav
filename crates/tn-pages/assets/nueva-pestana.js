// Saludo, fecha y hora de la página de nueva pestaña. Sin red y sin datos del usuario.
(function () {
  'use strict';

  var saludo = document.getElementById('saludo');
  var fecha = document.getElementById('fecha');
  var hora = document.getElementById('hora');
  var formatoFecha = new Intl.DateTimeFormat('es-CO', { weekday: 'long', day: 'numeric', month: 'long' });
  var formatoHora = new Intl.DateTimeFormat('es-CO', { hour: '2-digit', minute: '2-digit', hour12: false });
  var pendiente = 0;

  function pintar() {
    var ahora = new Date();
    var h = ahora.getHours();
    saludo.textContent = h < 12 ? 'Buenos días.' : h < 19 ? 'Buenas tardes.' : 'Buenas noches.';
    fecha.textContent = formatoFecha.format(ahora);
    hora.textContent = formatoHora.format(ahora);

    // Un solo temporizador, alineado al cambio de minuto. Con la pestaña oculta no se programa.
    clearTimeout(pendiente);
    if (!document.hidden) {
      pendiente = setTimeout(pintar, (60 - ahora.getSeconds()) * 1000 + 50);
    }
  }

  // Idea de la casa: cada pestaña nueva muestra la siguiente, para pasar por todos los
  // productos. Solo se guarda el número de la última; si no hay almacenamiento, una al azar.
  var notas = document.querySelectorAll('.notes li');
  if (notas.length) {
    var elegida = Math.floor(Math.random() * notas.length);
    try {
      var anterior = parseInt(localStorage.getItem('idea') || '', 10);
      if (anterior >= 0) {
        elegida = (anterior + 1) % notas.length;
      }
      localStorage.setItem('idea', String(elegida));
    } catch (e) {
      // Sin almacenamiento: queda la elegida al azar.
    }
    for (var i = 0; i < notas.length; i++) {
      notas[i].hidden = i !== elegida;
    }
  }

  // Cifra de la sesión y sitios frecuentes. Se piden al cargar y cuando la pestaña vuelve a
  // verse; sin temporizadores. Todo se pinta con textContent y un enlace solo lleva href si la
  // dirección es http o https.
  var webview = window.chrome && window.chrome.webview;
  var formatoNumero = new Intl.NumberFormat('es-CO');

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  function esWeb(direccion) {
    return typeof direccion === 'string' && /^https?:\/\//i.test(direccion);
  }

  function host(direccion) {
    try { return new URL(direccion).host.replace(/^www\./i, ''); } catch (e) { return ''; }
  }

  var formatoDecimal = new Intl.NumberFormat('es-CO', { maximumFractionDigits: 1 });

  function numero(valor) {
    var n = Number(valor);
    return isFinite(n) && n >= 0 ? Math.floor(n) : 0;
  }

  // 1 KB = 1024 bytes. Menos de 10 en la unidad lleva un decimal.
  function datos(bytes) {
    var unidades = ['KB', 'MB', 'GB', 'TB'];
    var valor = bytes / 1024;
    var i = 0;
    while (valor >= 1024 && i < unidades.length - 1) { valor /= 1024; i++; }
    var texto = valor < 10 ? formatoDecimal.format(valor) : formatoNumero.format(Math.round(valor));
    return texto + ' ' + unidades[i];
  }

  function tiempo(segundos) {
    if (segundos < 60) { return formatoNumero.format(segundos) + ' s'; }
    var minutos = Math.floor(segundos / 60);
    if (minutos < 60) { return formatoNumero.format(minutos) + ' min'; }
    var horas = Math.floor(minutos / 60);
    if (horas < 24) { return formatoNumero.format(horas) + ' h ' + (minutos % 60) + ' min'; }
    return formatoNumero.format(Math.floor(horas / 24)) + ' d ' + (horas % 24) + ' h';
  }

  function pintarCifras(datosInicio) {
    var historico = numero(datosInicio.historico);
    var sesion = numero(datosInicio.bloqueos);
    var reposo = numero(datosInicio.en_reposo);
    var cifras = document.getElementById('cifras');
    document.getElementById('bloqueos').textContent = formatoNumero.format(historico);
    // Con cero, la cifra baja de tamaño, el ahorro no se muestra y la línea explica que el
    // escudo ya trabaja.
    cifras.classList.toggle('is-zero', historico === 0);
    document.getElementById('bloqueos-txt').textContent = historico === 0
      ? 'Aún no hay bloqueos. El escudo ya está activo.'
      : historico === 1
        ? 'anuncio o rastreador bloqueado'
        : 'anuncios y rastreadores bloqueados';
    document.getElementById('ahorro').hidden = historico === 0;
    document.getElementById('ahorro-nota').hidden = historico === 0;
    document.getElementById('ahorro-datos').textContent = datos(numero(datosInicio.bytes_ahorrados));
    document.getElementById('ahorro-tiempo').textContent = tiempo(numero(datosInicio.segundos_ahorrados));
    document.getElementById('sesion').textContent = formatoNumero.format(sesion);
    document.getElementById('en-reposo').textContent = formatoNumero.format(reposo);
    document.getElementById('en-reposo-txt').textContent = reposo === 1 ? 'pestaña dormida' : 'pestañas dormidas';
    cifras.hidden = false;
  }

  function pintarSitios(sitios) {
    var contenedor = document.getElementById('sitios');
    var lista = document.getElementById('sitios-lista');
    lista.textContent = '';
    var validos = Array.isArray(sitios) ? sitios.filter(function (sitio) {
      return sitio && esWeb(sitio.url);
    }).slice(0, 8) : [];
    validos.forEach(function (sitio) {
      var nombre = host(sitio.url);
      var titulo = typeof sitio.titulo === 'string' && sitio.titulo.trim() ? sitio.titulo.trim() : nombre;
      // La inicial sale del nombre que se ve debajo, no del host (que puede ser una IP).
      var letra = /[0-9A-Za-zÀ-ÿ]/.exec(titulo || nombre || '');
      var inicial = letra ? letra[0].toUpperCase() : '?';
      var item = el('li');
      var enlace = el('a', 'site-link');
      enlace.href = sitio.url;
      enlace.title = nombre;
      enlace.appendChild(el('span', 'site-tile', inicial));
      enlace.appendChild(el('span', 'site-name', titulo));
      item.appendChild(enlace);
      lista.appendChild(item);
    });
    // Sin sitios, la sección no se muestra.
    contenedor.hidden = validos.length === 0;
    return validos.length;
  }

  // Aviso de ventana privada (siempre) o de perfil nuevo: este solo en un perfil que no es el
  // principal y mientras no tenga sitios frecuentes (recién creado). Todo con textContent.
  function pintarNotaPerfil(datosInicio, cantidadSitios) {
    var nota = document.getElementById('perfil-nota');
    if (datosInicio.tor === true) {
      nota.textContent = 'Ventana privada con Tor. Los sitios no ven su IP: la conexión pasa por la red '
        + 'Tor, así que es más lenta y algunos sitios piden verificación o no abren. El botón de arriba '
        + 'dice cómo va la conexión. Al cerrarla se borran el historial, las cookies y los datos de los '
        + 'sitios; los archivos que descargue sí se quedan.';
      nota.hidden = false;
      return;
    }
    if (datosInicio.privada === true) {
      nota.textContent = 'Ventana privada. Al cerrarla se borran el historial, las cookies y los datos '
        + 'de los sitios que abrió aquí. Los archivos que descargue sí se quedan, y los sitios y su '
        + 'proveedor de internet siguen viendo su conexión.';
      nota.hidden = false;
      return;
    }
    var perfil = typeof datosInicio.perfil === 'string' ? datosInicio.perfil.trim() : '';
    var principal = typeof datosInicio.principal === 'string' ? datosInicio.principal.trim() : '';
    var mostrar = datosInicio.es_principal === false && cantidadSitios === 0 && perfil !== '' && principal !== '';
    nota.textContent = mostrar
      ? 'Este es el perfil ' + perfil + '. Tiene sus propias cuentas, historial y marcadores; los del perfil '
        + principal + ' siguen en su ventana.'
      : '';
    nota.hidden = !mostrar;
  }

  // «Para empezar»: aparece si la dirección trae #empezar o la bienvenida dejó la marca, y
  // desaparece al usar uno de sus enlaces o al cerrarla. El almacenamiento puede faltar.
  function leerMarca() {
    try { return localStorage.getItem('empezar') === '1'; } catch (e) { return false; }
  }
  function ponerMarca() {
    try { localStorage.setItem('empezar', '1'); } catch (e) { /* sin almacenamiento */ }
  }
  function quitarMarca() {
    try { localStorage.removeItem('empezar'); } catch (e) { /* sin almacenamiento */ }
  }
  var empezar = document.getElementById('para-empezar');
  if (empezar) {
    if (location.hash === '#empezar') { ponerMarca(); }
    empezar.hidden = !(leerMarca() || location.hash === '#empezar');
    document.getElementById('empezar-cerrar').addEventListener('click', function () {
      quitarMarca();
      empezar.hidden = true;
    });
    Array.prototype.forEach.call(empezar.querySelectorAll('a'), function (enlace) {
      enlace.addEventListener('click', quitarMarca);
    });
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object' || datos.tipo !== 'inicio') { return; }
    pintarCifras(datos);
    pintarNotaPerfil(datos, pintarSitios(datos.sitios));
  }

  function pedirInicio() {
    if (webview) { webview.postMessage({ tipo: 'inicio-pedir' }); }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  document.addEventListener('visibilitychange', function () {
    pintar();
    if (!document.hidden) { pedirInicio(); }
  });
  pintar();
  pedirInicio();
})();
