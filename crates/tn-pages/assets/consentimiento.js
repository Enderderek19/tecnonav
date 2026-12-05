// Consentimiento de la primera ejecución. Solo envía al navegador lo que la persona marcó;
// el navegador lo guarda y luego abre la nueva pestaña con #empezar. Sin red.
(function () {
  'use strict';

  var VERSION = 1;
  var formulario = document.getElementById('formulario');
  var boton = document.getElementById('guardar');
  var estado = document.getElementById('estado');

  formulario.addEventListener('submit', function (evento) {
    evento.preventDefault();
    if (!(window.chrome && window.chrome.webview)) {
      estado.textContent = 'No se pudo guardar. Cierre y vuelva a abrir el navegador.';
      return;
    }
    // La nueva pestaña mostrará la fila «Para empezar» una sola vez. Las páginas internas
    // comparten origen: la marca se deja aquí aunque la dirección pierda el #empezar.
    try { localStorage.setItem('empezar', '1'); } catch (e) { /* sin almacenamiento: queda el #empezar */ }
    window.chrome.webview.postMessage({
      tipo: 'consentimiento',
      version: VERSION,
      smartscreen: document.getElementById('smartscreen').checked
    });
    boton.disabled = true;
    estado.textContent = 'Guardado';
  });
})();
