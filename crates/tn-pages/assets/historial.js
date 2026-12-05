// Página de historial. Pide filas al navegador y las pinta con textContent. Un enlace solo
// lleva href si la dirección es http o https.
(function () {
  'use strict';

  var ESPERA = 250;
  var webview = window.chrome && window.chrome.webview;

  var buscar = document.getElementById('buscar');
  var lista = document.getElementById('lista');
  var verMas = document.getElementById('ver-mas');
  var mensaje = document.getElementById('mensaje');
  var borrarElegidos = document.getElementById('borrar-elegidos');
  var eleccion = document.getElementById('eleccion');
  var cuantas = document.getElementById('cuantas');
  var cuantasTexto = document.getElementById('cuantas-texto');
  var panel = document.getElementById('vaciar');
  var formatoDia = new Intl.DateTimeFormat('es-CO', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  var formatoCorto = new Intl.DateTimeFormat('es-CO', { weekday: 'long', day: 'numeric', month: 'long' });
  var formatoHora = new Intl.DateTimeFormat('es-CO', { hour: '2-digit', minute: '2-digit', hour12: false });

  var filas = [];       // todo lo cargado hasta ahora
  var textoActual = '';
  var hayMas = false;
  var elegidos = {};
  var quitando = null;  // filas que se mandaron a borrar, para quitarlas sin volver al principio
  var borrandoDatos = false; // se mandó un borrado de datos de navegación
  var espera = 0;       // un temporizador corto, solo mientras se escribe

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function pedir(texto, desde) {
    textoActual = texto;
    enviar({ tipo: 'historial-pedir', texto: texto, desde: desde });
  }

  function avisar(texto, error) {
    mensaje.classList.remove('is-brief');
    mensaje.textContent = texto;
    mensaje.classList.toggle('is-error', !!error);
    if (texto && !error) {
      void mensaje.offsetWidth;
      mensaje.classList.add('is-brief');
    }
  }
  mensaje.addEventListener('click', function () { avisar(''); });

  function borrar(ids) {
    quitando = ids;
    enviar({ tipo: 'historial-borrar', ids: ids });
  }

  // Cuántas filas hay elegidas; la franja solo aparece si hay alguna.
  function pintarEleccion() {
    var n = Object.keys(elegidos).length;
    eleccion.hidden = !n;
    borrarElegidos.disabled = !n;
    cuantas.textContent = String(n);
    cuantasTexto.textContent = n === 1 ? 'página elegida' : 'páginas elegidas';
  }

  var NS = 'http://www.w3.org/2000/svg';
  function iconoBorrar() {
    var svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('class', 'ico');
    svg.setAttribute('aria-hidden', 'true');
    ['M18 6 6 18', 'm6 6 12 12'].forEach(function (d) {
      var p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      svg.appendChild(p);
    });
    return svg;
  }

  function recargar() {
    filas = [];
    elegidos = {};
    pedir(textoActual, 0);
  }

  function esWeb(direccion) {
    return /^https?:\/\//i.test(direccion);
  }

  function host(direccion) {
    try { return new URL(direccion).host; } catch (e) { return ''; }
  }

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  // «Hoy · martes 1 de diciembre», «Ayer · lunes 30 de noviembre»; los demás días llevan el año.
  function tituloDia(fecha) {
    var ahora = new Date();
    var inicioHoy = new Date(ahora.getFullYear(), ahora.getMonth(), ahora.getDate());
    var inicioDia = new Date(fecha.getFullYear(), fecha.getMonth(), fecha.getDate());
    var dias = Math.round((inicioHoy.getTime() - inicioDia.getTime()) / 86400000);
    if (dias === 0) { return 'Hoy · ' + formatoCorto.format(fecha).replace(',', ''); }
    if (dias === 1) { return 'Ayer · ' + formatoCorto.format(fecha).replace(',', ''); }
    return formatoDia.format(fecha);
  }

  function pintar() {
    lista.textContent = '';
    if (!filas.length) {
      var vacio = el('p', 'empty', textoActual
        ? 'Ninguna página coincide con su búsqueda. Pruebe con otra palabra o con parte de la dirección.'
        : 'Todavía no hay páginas en el historial. Las que visite aparecerán aquí, agrupadas por día.');
      lista.appendChild(vacio);
    }
    var diaActual = '';
    var grupo = null;
    filas.forEach(function (fila) {
      var fecha = new Date(fila.fecha);
      var dia = tituloDia(fecha);
      if (dia !== diaActual) {
        diaActual = dia;
        var seccion = el('section', 'day');
        seccion.appendChild(el('h2', '', dia));
        grupo = el('ul', 'rows');
        seccion.appendChild(grupo);
        lista.appendChild(seccion);
      }
      var titulo = fila.titulo || fila.url;
      var item = el('li', 'row' + (elegidos[fila.id] ? ' is-chosen' : ''));
      var casilla = document.createElement('input');
      casilla.type = 'checkbox';
      casilla.checked = !!elegidos[fila.id];
      casilla.setAttribute('aria-label', 'Elegir ' + titulo);
      casilla.addEventListener('change', function () {
        if (casilla.checked) { elegidos[fila.id] = true; } else { delete elegidos[fila.id]; }
        item.classList.toggle('is-chosen', casilla.checked);
        pintarEleccion();
      });
      item.appendChild(casilla);
      item.appendChild(el('span', 'time', formatoHora.format(fecha)));
      var texto = el('span', 'what');
      if (esWeb(fila.url)) {
        var enlace = el('a', 'title', titulo);
        enlace.href = fila.url;
        texto.appendChild(enlace);
      } else {
        texto.appendChild(el('span', 'title', titulo));
      }
      texto.appendChild(el('span', 'host', host(fila.url)));
      item.appendChild(texto);
      var quitar = el('button', 'icon-btn is-danger');
      quitar.type = 'button';
      quitar.title = 'Borrar del historial';
      quitar.setAttribute('aria-label', 'Borrar del historial ' + titulo);
      quitar.appendChild(iconoBorrar());
      quitar.addEventListener('click', function () { borrar([fila.id]); });
      item.appendChild(quitar);
      grupo.appendChild(item);
    });
    pintarEleccion();
    verMas.hidden = !hayMas;
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'historial') {
      if (datos.texto !== textoActual) { return; }
      filas = datos.desde === 0 ? datos.entradas.slice() : filas.concat(datos.entradas);
      hayMas = !!datos.mas;
      pintar();
    } else if (datos.tipo === 'listo') {
      if (borrandoDatos) {
        borrandoDatos = false;
        avisar('Listo. Se borraron los datos elegidos.');
        recargar();
      } else if (quitando) {
        // Lo borrado sale de la lista sin perder el lugar.
        var fuera = quitando;
        quitando = null;
        filas = filas.filter(function (f) { return fuera.indexOf(f.id) < 0; });
        fuera.forEach(function (id) { delete elegidos[id]; });
        avisar(fuera.length === 1 ? 'Se borró 1 página del historial.' : 'Se borraron ' + fuera.length + ' páginas del historial.');
        if (filas.length || !hayMas) { pintar(); } else { recargar(); }
      } else {
        recargar();
      }
    } else if (datos.tipo === 'error') {
      quitando = null;
      borrandoDatos = false;
      avisar(String(datos.mensaje || 'No se pudo completar la acción.'), true);
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  buscar.addEventListener('input', function () {
    clearTimeout(espera);
    espera = setTimeout(function () {
      filas = [];
      elegidos = {};
      pedir(buscar.value.trim(), 0);
    }, ESPERA);
  });

  verMas.addEventListener('click', function () {
    pedir(textoActual, filas.length);
  });

  borrarElegidos.addEventListener('click', function () {
    var ids = Object.keys(elegidos).map(Number);
    if (ids.length) { borrar(ids.slice(0, 500)); }
  });
  document.getElementById('quitar-eleccion').addEventListener('click', function () {
    elegidos = {};
    pintar();
  });

  var rango = document.getElementById('rango');
  var datoHistorial = document.getElementById('dato-historial');
  var datoCache = document.getElementById('dato-cache');
  var datoCookies = document.getElementById('dato-cookies');
  var confirmar = document.getElementById('confirmar-vaciar');
  var abrirPanel = document.getElementById('abrir-vaciar');

  // Sin ninguna casilla marcada no hay nada que borrar.
  function revisarCasillas() {
    confirmar.disabled = !(datoHistorial.checked || datoCache.checked || datoCookies.checked);
  }
  [datoHistorial, datoCache, datoCookies].forEach(function (c) {
    c.addEventListener('change', revisarCasillas);
  });

  function abrirBorrado() {
    panel.hidden = false;
    revisarCasillas();
    rango.focus();
  }
  // Sin el fragmento #borrar en la dirección, Ctrl+Shift+Supr vuelve a abrir el panel.
  function quitarFragmento() {
    if (window.location.hash === '#borrar') {
      try { history.replaceState(null, '', window.location.pathname + window.location.search); } catch (e) { /* sin historial de sesión */ }
    }
  }
  function cerrarBorrado() {
    panel.hidden = true;
    quitarFragmento();
    abrirPanel.focus();
  }

  abrirPanel.addEventListener('click', abrirBorrado);
  document.getElementById('cancelar-vaciar').addEventListener('click', cerrarBorrado);
  panel.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') { e.preventDefault(); cerrarBorrado(); }
  });
  confirmar.addEventListener('click', function () {
    if (confirmar.disabled) { return; }
    borrandoDatos = true;
    enviar({
      tipo: 'datos-borrar',
      rango: rango.value,
      historial: datoHistorial.checked,
      cache: datoCache.checked,
      cookies: datoCookies.checked
    });
    panel.hidden = true;
    quitarFragmento();
  });

  // Con #borrar en la dirección (por ejemplo desde Ctrl+Shift+Supr) el panel se abre de una vez.
  function mirarDireccion() {
    if (window.location.hash === '#borrar') { abrirBorrado(); }
  }
  window.addEventListener('hashchange', mirarDireccion);

  if (!webview) {
    avisar('Esta página solo funciona dentro de TECNO NAV.', true);
  }
  pedir('', 0);
  mirarDireccion();
})();
