// «¿Qué perfil quiere abrir?»: una tarjeta por perfil. Elegir una le pide al navegador abrir
// ese perfil; el navegador cierra esta ventana de paso o la deja como una más del perfil.
// Sin red.
(function () {
  'use strict';

  var webview = window.chrome && window.chrome.webview;
  var lista = document.getElementById('perfiles');
  var estado = document.getElementById('estado');
  var enviado = false;

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function colorValido(color) {
    return typeof color === 'string' && /^#[0-9A-Fa-f]{6}$/.test(color);
  }

  // Letra blanca sobre los colores oscuros y navy profundo sobre los claros.
  function tintaPara(color) {
    var r = parseInt(color.substr(1, 2), 16);
    var g = parseInt(color.substr(3, 2), 16);
    var b = parseInt(color.substr(5, 2), 16);
    return (0.299 * r + 0.587 * g + 0.114 * b) / 255 > 0.6 ? '#0B1E37' : '#FFFFFF';
  }

  function inicial(nombre) {
    var letras = Array.from(String(nombre || '').trim());
    return letras.length ? letras[0].toUpperCase() : '?';
  }

  function nodo(etiqueta, clase, texto) {
    var n = document.createElement(etiqueta);
    if (clase) { n.className = clase; }
    if (texto !== undefined) { n.textContent = texto; }
    return n;
  }

  function tarjeta(perfil) {
    var item = nodo('li');
    var boton = nodo('button', 'picker-card');
    boton.type = 'button';
    var avatar = nodo('span', 'picker-avatar', inicial(perfil.nombre));
    avatar.setAttribute('aria-hidden', 'true');
    if (colorValido(perfil.color)) {
      avatar.style.backgroundColor = perfil.color;
      avatar.style.color = tintaPara(perfil.color);
    }
    var nombre = String(perfil.nombre || '');
    boton.appendChild(avatar);
    boton.appendChild(nodo('span', 'picker-name', nombre));
    // Con otro nombre, la etiqueta dice cuál es el principal.
    if (perfil.principal && nombre.trim().toLowerCase() !== 'principal') {
      boton.appendChild(nodo('span', 'picker-tag', 'Principal'));
    }
    boton.addEventListener('click', function () {
      if (enviado) { return; }
      enviado = true;
      estado.textContent = 'Abriendo ' + nombre + '…';
      enviar({ tipo: 'perfil-abrir', id: perfil.id });
    });
    item.appendChild(boton);
    return item;
  }

  function pintar(contextos) {
    lista.textContent = '';
    contextos.forEach(function (perfil) {
      if (perfil && typeof perfil.id === 'number') { lista.appendChild(tarjeta(perfil)); }
    });
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'perfiles') {
      pintar(Array.isArray(datos.contextos) ? datos.contextos : []);
    } else if (datos.tipo === 'error') {
      enviado = false;
      estado.textContent = String(datos.mensaje || 'No se pudo abrir el perfil. Intente de nuevo.');
      enviar({ tipo: 'perfiles-pedir' });
    }
  }

  if (webview) {
    webview.addEventListener('message', alResponder);
    enviar({ tipo: 'perfiles-pedir' });
  } else {
    estado.textContent = 'No se pudo leer la lista de perfiles. Cierre esta ventana e intente de nuevo.';
  }
})();
