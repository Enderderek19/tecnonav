// Consentimiento de la primera ejecución. Solo envía al navegador lo que la persona marcó;
// el navegador lo guarda y luego abre la nueva pestaña (con #empezar la primera vez). Sin red.
(function () {
  'use strict';

  var VERSION = 2;
  var formulario = document.getElementById('formulario');
  var boton = document.getElementById('guardar');
  var estado = document.getElementById('estado');
  // Marcas del navegador en el ancla: «novedad» (ya había respondido una versión anterior),
  // «smartscreen» (la tenía encendida) y «portatil» (esta copia no se actualiza sola).
  var marcas = location.hash.slice(1).split(',');
  var novedad = marcas.indexOf('novedad') !== -1;
  if (novedad) {
    document.title = 'Novedad en TECNO NAV';
    document.getElementById('titulo').textContent = 'Hay una opción nueva en TECNO NAV';
    document.getElementById('lineas').hidden = true;
    document.getElementById('novedad').hidden = false;
    boton.textContent = 'Guardar y continuar';
    if (marcas.indexOf('smartscreen') !== -1) {
      document.getElementById('smartscreen').checked = true;
      document.getElementById('tag-smartscreen').textContent =
        'Opcional · usted la tiene encendida · se cambia después en Ajustes';
    }
  }
  if (marcas.indexOf('portatil') !== -1) {
    document.getElementById('nota-portatil').hidden = false;
  }

  formulario.addEventListener('submit', function (evento) {
    evento.preventDefault();
    if (!(window.chrome && window.chrome.webview)) {
      estado.classList.add('is-error');
      estado.textContent = 'No se pudo guardar. Cierre y vuelva a abrir el navegador.';
      return;
    }
    // La nueva pestaña mostrará la fila «Para empezar» una sola vez. Las páginas internas
    // comparten origen: la marca se deja aquí aunque la dirección pierda el #empezar.
    if (!novedad) {
      try { localStorage.setItem('empezar', '1'); } catch (e) { /* sin almacenamiento: queda el #empezar */ }
    }
    window.chrome.webview.postMessage({
      tipo: 'consentimiento',
      version: VERSION,
      smartscreen: document.getElementById('smartscreen').checked,
      actualizaciones: document.getElementById('actualizaciones').checked
    });
    boton.disabled = true;
    estado.textContent = 'Guardado';
  });
})();
