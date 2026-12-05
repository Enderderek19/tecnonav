// Importar marcadores e historial de Brave y Chrome. Pide al navegador la lista de perfiles
// detectados y, cuando la persona pulsa Importar, le manda cuál y qué traer. Nunca recibe ni
// muestra rutas. Todo se pinta con textContent. Sin red y sin temporizadores.
(function () {
  'use strict';

  var webview = window.chrome && window.chrome.webview;
  var formulario = document.getElementById('formulario');
  var contenedor = document.getElementById('fuentes');
  var ayuda = document.getElementById('origen-ayuda');
  var marcadores = document.getElementById('marcadores');
  var historial = document.getElementById('historial');
  var boton = document.getElementById('importar');
  var estado = document.getElementById('estado');
  var resultado = document.getElementById('resultado');
  var resumen = document.getElementById('resumen');

  var fuentes = [];
  var ocupado = false;

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  function entero(valor) {
    var n = Number(valor);
    return isFinite(n) && n >= 0 ? Math.floor(n) : 0;
  }

  function cifra(valor) {
    return entero(valor).toLocaleString('es-CO');
  }

  // Índice de la fuente elegida, o -1.
  function elegida() {
    var radio = contenedor.querySelector('input[name="fuente"]:checked');
    return radio ? Number(radio.value) : -1;
  }

  // Cada casilla solo se puede marcar si la fuente elegida tiene esa parte.
  function ajustarCasillas() {
    var fuente = fuentes[elegida()];
    if (!fuente) { return; }
    marcadores.disabled = !fuente.marcadores;
    historial.disabled = !fuente.historial;
    marcadores.checked = !!fuente.marcadores;
    historial.checked = !!fuente.historial;
  }

  function detalle(fuente) {
    if (fuente.marcadores && fuente.historial) { return 'Marcadores e historial'; }
    if (fuente.marcadores) { return 'Solo marcadores'; }
    if (fuente.historial) { return 'Solo historial'; }
    return 'Sin datos';
  }

  function pintarFuentes(datos) {
    fuentes = Array.isArray(datos.fuentes) ? datos.fuentes : [];
    contenedor.textContent = '';
    if (!fuentes.length) {
      ayuda.textContent = 'No se encontró Brave ni Chrome con marcadores o historial en este equipo.';
      boton.disabled = true;
      estado.textContent = '';
      return;
    }
    ayuda.textContent = 'Estos son los perfiles de Brave y Chrome que hay en este equipo. Elija uno.';
    fuentes.forEach(function (fuente, i) {
      var etiqueta = el('label', 'option');
      var radio = document.createElement('input');
      radio.type = 'radio';
      radio.name = 'fuente';
      radio.value = String(i);
      radio.checked = i === 0;
      radio.addEventListener('change', ajustarCasillas);
      etiqueta.appendChild(radio);
      var texto = el('span', 'option-text');
      texto.appendChild(el('span', 'option-name', String(fuente.navegador) + ' · ' + String(fuente.perfil)));
      texto.appendChild(el('span', 'option-meta', detalle(fuente)));
      etiqueta.appendChild(texto);
      contenedor.appendChild(etiqueta);
    });
    ajustarCasillas();
    boton.disabled = ocupado;
    estado.textContent = '';
  }

  function fila(nombre, valor) {
    var item = el('li', 'row');
    item.appendChild(el('span', 'what', nombre));
    item.appendChild(el('span', 'num', cifra(valor)));
    return item;
  }

  function pintarResultado(datos) {
    resumen.textContent = '';
    resumen.appendChild(fila('Marcadores nuevos', datos.marcadores));
    resumen.appendChild(fila('Direcciones del historial revisadas', datos.historial));
    resumen.appendChild(fila('Visitas nuevas', datos.visitas));
    resumen.appendChild(fila('Omitidos (no válidos o repetidos)', datos.omitidos));
    resultado.hidden = false;
  }

  function terminar(texto, error) {
    ocupado = false;
    boton.disabled = !fuentes.length;
    boton.textContent = 'Importar';
    estado.textContent = texto;
    estado.classList.toggle('is-error', !!error);
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'importar-fuentes') {
      pintarFuentes(datos);
    } else if (datos.tipo === 'importado') {
      terminar('Listo. La importación terminó.');
      pintarResultado(datos);
    } else if (datos.tipo === 'error') {
      terminar(String(datos.mensaje || 'No se pudo importar. Intente de nuevo.'), true);
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  formulario.addEventListener('submit', function (evento) {
    evento.preventDefault();
    if (ocupado) { return; }
    var indice = elegida();
    if (indice < 0 || !fuentes[indice]) { return; }
    var traerMarcadores = marcadores.checked && !marcadores.disabled;
    var traerHistorial = historial.checked && !historial.disabled;
    if (!traerMarcadores && !traerHistorial) {
      estado.textContent = 'Marque al menos una opción.';
      return;
    }
    ocupado = true;
    boton.disabled = true;
    resultado.hidden = true;
    estado.textContent = '';
    estado.classList.remove('is-error');
    boton.textContent = 'Importando…';
    enviar({ tipo: 'importar', fuente: indice, marcadores: traerMarcadores, historial: traerHistorial });
  });

  if (!webview) {
    estado.textContent = 'Esta página solo funciona dentro de TECNO NAV.';
  } else {
    estado.textContent = 'Buscando perfiles…';
    enviar({ tipo: 'importar-fuentes' });
  }
})();
