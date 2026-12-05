// Página de descargas. Pide la lista al navegador y la pinta con textContent. Quitar de la lista
// no borra el archivo. Sin red; el único temporizador es el corto de la búsqueda mientras se escribe.
(function () {
  'use strict';

  var ESPERA = 250;
  var webview = window.chrome && window.chrome.webview;

  var buscar = document.getElementById('buscar');
  var lista = document.getElementById('lista');
  var verMas = document.getElementById('ver-mas');
  var mensaje = document.getElementById('mensaje');
  var panel = document.getElementById('vaciar');
  var abrirPanel = document.getElementById('abrir-vaciar');
  var formatoDia = new Intl.DateTimeFormat('es-CO', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  var formatoCorto = new Intl.DateTimeFormat('es-CO', { weekday: 'long', day: 'numeric', month: 'long' });
  var formatoHora = new Intl.DateTimeFormat('es-CO', { hour: '2-digit', minute: '2-digit', hour12: false });
  var formatoDecimal = new Intl.NumberFormat('es-CO', { maximumFractionDigits: 1 });
  var formatoNumero = new Intl.NumberFormat('es-CO');

  var filas = [];       // todo lo cargado hasta ahora
  var textoActual = '';
  var hayMas = false;
  var quitando = null;  // ids que se mandaron a quitar, para sacarlos sin volver al principio
  var vaciando = false; // se mandó vaciar la lista
  var espera = 0;       // un temporizador corto, solo mientras se escribe
  var iconos = new Map(); // icono de Windows de cada tipo de archivo, ya listo para dibujar

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function pedir(texto, desde) {
    textoActual = texto;
    enviar({ tipo: 'descargas-pedir', texto: texto, desde: desde });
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

  var NS = 'http://www.w3.org/2000/svg';
  var ICONOS = {
    carpeta: ['M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z'],
    quitar: ['M18 6 6 18', 'm6 6 12 12']
  };
  function icono(nombre) {
    var svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('class', 'ico');
    svg.setAttribute('aria-hidden', 'true');
    ICONOS[nombre].forEach(function (d) {
      var p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      svg.appendChild(p);
    });
    return svg;
  }

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  function botonIcono(nombreIcono, etiqueta, clase, alPulsar) {
    var b = el('button', 'icon-btn' + (clase ? ' ' + clase : ''));
    b.type = 'button';
    b.title = etiqueta;
    b.setAttribute('aria-label', etiqueta);
    b.appendChild(icono(nombreIcono));
    b.addEventListener('click', alPulsar);
    return b;
  }

  // Los iconos llegan del navegador en píxeles: se dibujan en un canvas, sin cargar imágenes.
  function leerIcono(dato) {
    var lado = Number(dato && dato.lado);
    if (!dato || typeof dato.tipo !== 'string' || typeof dato.datos !== 'string') { return; }
    if (!(lado >= 1 && lado <= 256) || Math.floor(lado) !== lado) { return; }
    var crudo;
    try { crudo = atob(dato.datos); } catch (e) { return; }
    if (crudo.length !== lado * lado * 4) { return; }
    var pixeles = new Uint8ClampedArray(crudo.length);
    for (var i = 0; i < crudo.length; i++) { pixeles[i] = crudo.charCodeAt(i); }
    iconos.set(dato.tipo, new ImageData(pixeles, lado, lado));
  }

  function dibujarIcono(canvas) {
    var imagen = iconos.get(canvas.dataset.tipo);
    if (!imagen || canvas.dataset.listo) { return; }
    canvas.width = imagen.width;
    canvas.height = imagen.height;
    canvas.getContext('2d').putImageData(imagen, 0, 0);
    canvas.dataset.listo = '1';
  }

  function iconoDe(tipo) {
    var canvas = el('canvas', 'dl-icon');
    canvas.width = 32;
    canvas.height = 32;
    canvas.dataset.tipo = tipo;
    canvas.setAttribute('aria-hidden', 'true');
    dibujarIcono(canvas);
    return canvas;
  }

  // 1 KB = 1024 bytes. Menos de 10 en la unidad lleva un decimal.
  function tamano(bytes) {
    var n = Number(bytes);
    if (!isFinite(n) || n < 0) { n = 0; }
    var unidades = ['KB', 'MB', 'GB', 'TB'];
    var valor = n / 1024;
    var i = 0;
    while (valor >= 1024 && i < unidades.length - 1) { valor /= 1024; i++; }
    var texto = valor < 10 ? formatoDecimal.format(valor) : formatoNumero.format(Math.round(valor));
    return texto + ' ' + unidades[i];
  }

  function recargar() {
    filas = [];
    pedir(textoActual, 0);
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

  var NOTAS = { cancelada: 'Cancelada', fallida: 'No se pudo descargar' };

  function pintar() {
    lista.textContent = '';
    if (!filas.length) {
      lista.appendChild(el('p', 'empty', textoActual
        ? 'Ninguna descarga coincide con su búsqueda. Pruebe con otra palabra o con parte del sitio.'
        : 'Todavía no ha descargado nada. Lo que descargue aparecerá aquí, aunque cierre TECNO NAV.'));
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
      var archivo = String(fila.archivo || '');
      var item = el('li', 'row');
      item.appendChild(el('span', 'time', formatoHora.format(fecha)));
      var figura = iconoDe(String(fila.tipo || ''));
      item.appendChild(figura);

      var texto = el('span', 'what');
      if (fila.estado === 'lista' && fila.existe) {
        var abrir = el('button', 'title dl-open', archivo);
        abrir.type = 'button';
        abrir.title = 'Abrir ' + archivo;
        abrir.addEventListener('click', function () { enviar({ tipo: 'descarga-abrir', id: fila.id }); });
        texto.appendChild(abrir);
      } else {
        figura.classList.add('is-gone');
        texto.appendChild(el('span', 'title dl-gone', archivo));
        var nota = fila.estado === 'lista' ? 'Ya no está en la carpeta' : (NOTAS[fila.estado] || 'No disponible');
        texto.appendChild(el('span', 'dl-note', nota));
      }
      texto.appendChild(el('span', 'host', String(fila.sitio || '')));
      item.appendChild(texto);
      item.appendChild(el('span', 'num dl-size', fila.estado === 'lista' ? tamano(fila.bytes) : ''));

      var mostrar = botonIcono('carpeta', 'Mostrar en la carpeta', 'dl-act', function () {
        enviar({ tipo: 'descarga-mostrar', id: fila.id });
      });
      mostrar.setAttribute('aria-label', 'Mostrar en la carpeta ' + archivo);
      mostrar.disabled = !fila.existe;
      item.appendChild(mostrar);
      var quitar = botonIcono('quitar', 'Quitar de la lista', 'dl-act is-danger', function () {
        quitando = [fila.id];
        enviar({ tipo: 'descargas-borrar', ids: [fila.id] });
      });
      quitar.setAttribute('aria-label', 'Quitar de la lista ' + archivo);
      item.appendChild(quitar);
      grupo.appendChild(item);
    });
    verMas.hidden = !hayMas;
    // Sin nada en la lista no hay qué borrar.
    if (!textoActual) {
      var teniaFoco = document.activeElement === abrirPanel;
      abrirPanel.hidden = !filas.length;
      // Si el botón tenía el foco y desaparece con la lista vacía, el foco pasa al buscador.
      if (teniaFoco && abrirPanel.hidden) { buscar.focus(); }
    }
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'descargas') {
      if (datos.texto !== textoActual) { return; }
      var entradas = datos.entradas || [];
      filas = datos.desde === 0 ? entradas.slice() : filas.concat(entradas);
      hayMas = !!datos.mas;
      pintar();
    } else if (datos.tipo === 'iconos') {
      (Array.isArray(datos.iconos) ? datos.iconos : []).forEach(leerIcono);
      Array.prototype.forEach.call(lista.querySelectorAll('.dl-icon'), dibujarIcono);
    } else if (datos.tipo === 'listo') {
      if (vaciando) {
        vaciando = false;
        avisar('Se borró la lista de descargas. Los archivos siguen en su carpeta.');
        recargar();
      } else if (quitando) {
        var fuera = quitando;
        quitando = null;
        filas = filas.filter(function (f) { return fuera.indexOf(f.id) < 0; });
        avisar('Se quitó de la lista. El archivo sigue en su carpeta.');
        if (filas.length || !hayMas) { pintar(); } else { recargar(); }
      }
    } else if (datos.tipo === 'error') {
      quitando = null;
      vaciando = false;
      avisar(String(datos.mensaje || 'No se pudo completar la acción.'), true);
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  buscar.addEventListener('input', function () {
    clearTimeout(espera);
    espera = setTimeout(function () {
      filas = [];
      pedir(buscar.value.trim(), 0);
    }, ESPERA);
  });

  verMas.addEventListener('click', function () {
    pedir(textoActual, filas.length);
  });

  document.getElementById('abrir-carpeta').addEventListener('click', function () {
    enviar({ tipo: 'descargas-carpeta' });
  });

  function cerrarPanel() {
    panel.hidden = true;
    abrirPanel.focus();
  }
  abrirPanel.addEventListener('click', function () {
    panel.hidden = false;
    document.getElementById('cancelar-vaciar').focus();
  });
  document.getElementById('cancelar-vaciar').addEventListener('click', cerrarPanel);
  panel.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') { e.preventDefault(); cerrarPanel(); }
  });
  document.getElementById('confirmar-vaciar').addEventListener('click', function () {
    vaciando = true;
    enviar({ tipo: 'descargas-vaciar' });
    panel.hidden = true;
    abrirPanel.focus();
  });

  if (!webview) {
    avisar('Esta página solo funciona dentro de TECNO NAV.', true);
  }
  pedir('', 0);
})();
