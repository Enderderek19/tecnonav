// Página de aviso del escudo. La dirección detenida llega en el fragmento, que no viaja a
// ningún servidor. Aquí solo se muestra su host, como texto. Las decisiones las toma el
// navegador: esta página solo avisa cuál botón se pulsó.
(function () {
  'use strict';

  var sitio = document.getElementById('sitio');
  try {
    var detenida = new URL(decodeURIComponent(location.hash.slice(1)));
    sitio.textContent = detenida.host;
  } catch (error) {
    // Fragmento ausente o mal formado: queda el texto por defecto.
  }

  function avisar(mensaje) {
    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.postMessage(mensaje);
    }
  }

  document.getElementById('volver').addEventListener('click', function () {
    avisar({ tipo: 'aviso-volver' });
  });
  document.getElementById('continuar').addEventListener('click', function () {
    avisar({ tipo: 'aviso-continuar' });
  });
})();
