// Página de ajustes. Pide el estado completo al navegador, lo pinta con textContent y envía un
// mensaje por cada cambio; después de cada cambio vuelve a pedir el estado. Sin red y sin
// temporizadores. Los permisos de sitios se piden solo al abrir su pestaña.
(function () {
  'use strict';

  var webview = window.chrome && window.chrome.webview;

  var mensaje = document.getElementById('mensaje');
  var tema = document.getElementById('tema');
  var noche = document.getElementById('noche');
  var barraMarcadores = document.getElementById('barra-marcadores');
  var sitiosClaros = document.getElementById('sitios-claros');
  var smartscreen = document.getElementById('smartscreen');
  var actualizaciones = document.getElementById('actualizaciones');
  var actualizacionesPortatil = document.getElementById('actualizaciones-portatil');
  var devReinicio = document.getElementById('dev-reinicio');
  var devReinicioTexto = document.getElementById('dev-reinicio-texto');
  var devReiniciar = document.getElementById('dev-reiniciar');
  var devPedida = document.getElementById('dev-pedida');
  var devSugeridos = document.getElementById('dev-sugeridos');
  var devSitios = document.getElementById('dev-sitios');
  var devNuevo = document.getElementById('dev-nuevo');
  var devAgregar = document.getElementById('dev-agregar');
  var devLocalhost = document.getElementById('dev-localhost');
  var devExperimentales = document.getElementById('dev-experimentales');
  var devCamara = document.getElementById('dev-camara');
  // Lo escrito en «Agregar un sitio» mientras la aplicación lo revisa: vuelve al campo si falla.
  var devPendiente = null;
  var predeterminadoTexto = document.getElementById('predeterminado-texto');
  var predeterminadoBoton = document.getElementById('predeterminado-boton');
  var descargasCarpeta = document.getElementById('descargas-carpeta');
  var descargasCambiar = document.getElementById('descargas-cambiar');
  var descargasNormal = document.getElementById('descargas-normal');
  var descargasPreguntar = document.getElementById('descargas-preguntar');
  var permisos = document.getElementById('permisos');
  var sinConsentimiento = document.getElementById('sin-consentimiento');
  var sitios = document.getElementById('sitios');
  var memSuspender = document.getElementById('mem-suspender');
  var memDescartar = document.getElementById('mem-descartar');
  var memPestanas = document.getElementById('mem-pestanas');
  var listaContextos = document.getElementById('lista-contextos');
  var nuevoContexto = document.getElementById('nuevo-contexto');
  var crearContexto = document.getElementById('crear-contexto');

  // Plazos legibles, en segundos.
  var PLAZOS_SUSPENDER = [60, 300, 600, 900, 1800, 3600, 14400];
  var PLAZOS_DESCARTAR = [900, 1800, 3600, 7200, 14400, 43200, 86400];
  var PESTANAS = [2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 30];

  var estado = null;

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function pedir() {
    enviar({ tipo: 'ajustes-pedir' });
  }

  function pedirPermisos() {
    enviar({ tipo: 'permisos-pedir' });
  }

  // Los avisos se van solos (lo hace la hoja de estilos); los errores se quedan hasta pulsarlos.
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

  // Una sección a la vez, la que dice la dirección (#perfiles). Sin sección, la primera.
  // Los nombres de antes (#personas, #memoria) siguen llevando a su sección nueva. La
  // aplicación puede cambiar el fragmento con la página ya abierta: se atiende hashchange.
  var secciones = document.querySelectorAll('main > section');
  var pestanas = document.querySelectorAll('.tab');
  var ALIAS = { personas: 'perfiles', memoria: 'rendimiento' };
  function mostrarSeccion() {
    // `#desarrollo/bandera` llega desde chrome://flags/#bandera: se abre Desarrollo y se señala.
    var partes = location.hash.slice(1).split('/');
    var pedida = partes[0];
    var bandera = partes.length > 1 ? partes[1] : '';
    if (Object.prototype.hasOwnProperty.call(ALIAS, pedida)) { pedida = ALIAS[pedida]; }
    var hay = Array.prototype.some.call(secciones, function (s) { return s.id === pedida; });
    if (!hay) { pedida = secciones[0].id; }
    Array.prototype.forEach.call(secciones, function (s) { s.hidden = s.id !== pedida; });
    Array.prototype.forEach.call(pestanas, function (p) {
      if (p.getAttribute('href') === '#' + pedida) {
        p.setAttribute('aria-current', 'true');
      } else {
        p.removeAttribute('aria-current');
      }
    });
    window.scrollTo(0, 0);
    // La lista de permisos solo se pide cuando se abre la pestaña que la muestra.
    if (pedida === 'privacidad') { pedirPermisos(); }
    if (pedida === 'desarrollo') { senalarBandera(bandera); }
  }

  // Señala la opción que corresponde a una bandera de chrome://flags, o dice que no está.
  function senalarBandera(bandera) {
    Array.prototype.forEach.call(document.querySelectorAll('.dev-flag.is-pedida'), function (n) {
      n.classList.remove('is-pedida');
    });
    devPedida.hidden = true;
    if (!/^[a-z0-9-]{1,100}$/.test(bandera)) { return; }
    var opcion = document.querySelector('.dev-flag[data-bandera="' + bandera + '"]');
    if (opcion) {
      opcion.classList.add('is-pedida');
      opcion.scrollIntoView({ block: 'center' });
      return;
    }
    devPedida.textContent = 'La opción «' + bandera + '» de chrome://flags no está en TECNO NAV. Estas son las que sí tiene.';
    devPedida.hidden = false;
  }
  window.addEventListener('hashchange', mostrarSeccion);
  // Cambiar de pestaña no deja una entrada en el historial de la vista por cada una.
  Array.prototype.forEach.call(pestanas, function (p) {
    p.addEventListener('click', function (evento) {
      evento.preventDefault();
      location.replace(p.getAttribute('href'));
    });
  });
  mostrarSeccion();

  // Hasta la primera respuesta los controles no muestran un estado falso.
  function bloquear(si) {
    var controles = document.querySelectorAll('main input, main select, main button');
    for (var i = 0; i < controles.length; i++) { controles[i].disabled = si; }
  }

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  function formatoSegundos(segundos) {
    if (segundos < 60) { return segundos + ' s'; }
    if (segundos % 3600 === 0) {
      var horas = segundos / 3600;
      return horas + (horas === 1 ? ' hora' : ' horas');
    }
    var minutos = Math.round(segundos / 60);
    return minutos + (minutos === 1 ? ' minuto' : ' minutos');
  }

  // Llena un select con las opciones y deja elegido el valor actual. Si el valor actual no
  // está entre las opciones (el archivo de ajustes se editó a mano), se agrega aparte.
  function llenar(select, valores, actual, formato) {
    var lista = valores.slice();
    if (lista.indexOf(actual) < 0) {
      lista.push(actual);
      lista.sort(function (a, b) { return a - b; });
    }
    select.textContent = '';
    lista.forEach(function (valor) {
      var opcion = document.createElement('option');
      opcion.value = String(valor);
      opcion.textContent = formato(valor);
      select.appendChild(opcion);
    });
    select.value = String(actual);
  }

  function colorValido(color) {
    return typeof color === 'string' && /^#[0-9A-Fa-f]{6}$/.test(color);
  }

  function punto(color) {
    var nodo = el('span', 'dot');
    nodo.setAttribute('aria-hidden', 'true');
    if (colorValido(color)) { nodo.style.backgroundColor = color; }
    return nodo;
  }

  function pintarSitios(lista) {
    sitios.textContent = '';
    if (!lista.length) {
      sitios.appendChild(el('li', 'empty', 'Ningún sitio está en pausa. Aparecerán aquí los que pause con el botón del escudo.'));
      return;
    }
    llenarSitios(sitios, lista, 'sitio-reanudar', 'Quitar de la pausa a ');
  }

  function pintarSitiosClaros(lista) {
    sitiosClaros.textContent = '';
    document.getElementById('noche-sitios').hidden = !lista.length;
    llenarSitios(sitiosClaros, lista, 'sitio-noche', 'Volver a oscurecer ');
  }

  function llenarSitios(destino, lista, tipo, rotulo) {
    lista.forEach(function (host) {
      var fila = el('li', 'row');
      var texto = el('span', 'what');
      texto.appendChild(el('span', 'host', host));
      fila.appendChild(texto);
      var acciones = el('span', 'row-actions');
      var quitar = el('button', 'btn-mini', 'Quitar');
      quitar.type = 'button';
      quitar.setAttribute('aria-label', rotulo + host);
      quitar.addEventListener('click', function () {
        enviar({ tipo: tipo, host: host });
      });
      acciones.appendChild(quitar);
      fila.appendChild(acciones);
      destino.appendChild(fila);
    });
  }

  // Sitios con el desglose abierto: siguen abiertos cuando llega la lista nueva tras un cambio.
  var sitiosAbiertos = new Set();
  var permisoCambiado = false;
  var ESTADOS = [['preguntar', 'Preguntar'], ['permitir', 'Permitir'], ['bloquear', 'Bloquear']];

  // Resumen de un sitio con los nombres: se lee sin abrirlo.
  function resumenSitio(estados, clases) {
    var permitidos = [], bloqueados = [];
    clases.forEach(function (clase) {
      if (!clase || typeof clase.permiso !== 'string') { return; }
      var nombre = String(clase.nombre || clase.permiso);
      if (estados[clase.permiso] === 'permitir') { permitidos.push(nombre); }
      if (estados[clase.permiso] === 'bloquear') { bloqueados.push(nombre); }
    });
    var partes = [];
    if (permitidos.length) { partes.push((permitidos.length === 1 ? 'Permitido: ' : 'Permitidos: ') + permitidos.join(', ')); }
    if (bloqueados.length) { partes.push((bloqueados.length === 1 ? 'Bloqueado: ' : 'Bloqueados: ') + bloqueados.join(', ')); }
    return partes.join(' · ');
  }

  // Como lo muestran los navegadores: sin «https://» ni la barra final. Lo demás se ve tal cual.
  function sitioVisible(origen) {
    return origen.replace(/^https:\/\//, '').replace(/\/$/, '');
  }

  // Un sitio: su resumen y, al abrirlo, todos los permisos con su respuesta.
  function pintarSitio(origen, estados, clases, indice) {
    var item = el('li', 'perm-site');
    var detalle = document.createElement('details');
    detalle.open = sitiosAbiertos.has(origen);
    detalle.addEventListener('toggle', function () {
      if (detalle.open) { sitiosAbiertos.add(origen); } else { sitiosAbiertos.delete(origen); }
    });
    var cabeza = el('summary', 'perm-head');
    var texto = el('span', 'perm-site-text');
    texto.appendChild(el('span', 'perm-host', sitioVisible(origen)));
    texto.appendChild(el('span', 'perm-summary', resumenSitio(estados, clases)));
    cabeza.appendChild(texto);
    detalle.appendChild(cabeza);
    var lista = el('ul', 'perm-list');
    clases.forEach(function (clase, n) {
      if (!clase || typeof clase.permiso !== 'string') { return; }
      var fila = el('li', 'perm-row');
      var id = 'perm-' + indice + '-' + n;
      var texto = el('span', 'perm-text');
      var nombre = el('label', 'perm-name', String(clase.nombre || clase.permiso));
      nombre.htmlFor = id;
      texto.appendChild(nombre);
      texto.appendChild(el('span', 'perm-detail', String(clase.detalle || '')));
      fila.appendChild(texto);
      var selector = el('select', 'field perm-choice');
      selector.id = id;
      ESTADOS.forEach(function (estado) {
        var opcion = el('option', '', estado[1]);
        opcion.value = estado[0];
        selector.appendChild(opcion);
      });
      var actual = estados[clase.permiso] || 'preguntar';
      selector.value = actual;
      if (actual !== 'preguntar') { selector.classList.add('is-' + actual); }
      selector.addEventListener('change', function () {
        selector.disabled = true;
        permisoCambiado = true;
        enviar({ tipo: 'permiso-fijar', origen: origen, permisos: [clase.permiso], estado: selector.value });
      });
      fila.appendChild(selector);
      lista.appendChild(fila);
    });
    detalle.appendChild(lista);
    var pie = el('div', 'perm-foot');
    var restablecer = el('button', 'btn-mini', 'Restablecer todos');
    restablecer.type = 'button';
    restablecer.setAttribute('aria-label', 'Restablecer todos los permisos de ' + sitioVisible(origen) + ': volverán a preguntar');
    restablecer.addEventListener('click', function () {
      restablecer.disabled = true;
      permisoCambiado = true;
      sitiosAbiertos.delete(origen);
      enviar({ tipo: 'permiso-fijar', origen: origen, permisos: Object.keys(estados), estado: 'preguntar' });
    });
    pie.appendChild(el('span', 'perm-foot-text', 'Todos vuelven a «Preguntar» y el sitio sale de esta lista.'));
    pie.appendChild(restablecer);
    detalle.appendChild(pie);
    item.appendChild(detalle);
    return item;
  }

  function pintarPermisos(entradas, clases) {
    permisos.textContent = '';
    if (permisoCambiado) {
      permisoCambiado = false;
      avisar('Listo. El permiso quedó guardado.');
    }
    // Las respuestas llegan una por sitio y permiso; se juntan por sitio, en el orden recibido.
    var sitios = new Map();
    entradas.forEach(function (entrada) {
      if (!entrada || typeof entrada.origen !== 'string' || typeof entrada.permiso !== 'string') { return; }
      if (!sitios.has(entrada.origen)) { sitios.set(entrada.origen, {}); }
      sitios.get(entrada.origen)[entrada.permiso] = entrada.permitido ? 'permitir' : 'bloquear';
    });
    if (!sitios.size) {
      permisos.appendChild(el('li', 'empty', 'Ningún sitio tiene un permiso guardado. Cuando un sitio le pida algo y usted responda, aparecerá aquí con todos sus permisos.'));
      return;
    }
    var indice = 0;
    sitios.forEach(function (estados, origen) {
      permisos.appendChild(pintarSitio(origen, estados, clases, indice++));
    });
  }

  // El texto de «Navegador predeterminado» según lo que supo el navegador: sí, no o no se sabe.
  function pintarPredeterminado(valor) {
    if (valor === true) {
      predeterminadoTexto.textContent = 'TECNO NAV es su navegador predeterminado.';
      predeterminadoBoton.hidden = true;
    } else if (valor === false) {
      predeterminadoTexto.textContent = 'TECNO NAV no es su navegador predeterminado.';
      predeterminadoBoton.hidden = false;
    } else {
      predeterminadoTexto.textContent = 'Esta copia no está registrada en Windows. Use el instalador de TECNO NAV para poder elegirlo.';
      predeterminadoBoton.hidden = true;
    }
  }

  // Un nombre de perfil escrito y sin guardar no se pierde si el navegador manda el estado solo.
  function hayNombreSinGuardar() {
    var campos = listaContextos.querySelectorAll('input.field');
    for (var i = 0; i < campos.length; i++) {
      if (campos[i].original !== undefined && campos[i].value !== campos[i].original) { return true; }
    }
    return false;
  }

  function pintarContextos(contextos, soloLectura) {
    listaContextos.textContent = '';
    contextos.forEach(function (contexto) {
      var fila = el('li', 'row');
      fila.appendChild(punto(contexto.color));
      var campo = el('input', 'field');
      campo.type = 'text';
      campo.maxLength = 40;
      campo.value = contexto.nombre;
      campo.original = contexto.nombre; // para saber si hay un cambio sin guardar
      campo.autocomplete = 'off';
      campo.setAttribute('aria-label', 'Nombre del perfil ' + contexto.nombre);
      campo.disabled = soloLectura;
      fila.appendChild(campo);
      if (contexto.principal) { fila.appendChild(el('span', 'tag', 'Principal')); }
      var acciones = el('span', 'row-actions');
      var guardar = el('button', 'btn-mini', 'Guardar nombre');
      guardar.type = 'button';
      // Solo aparece cuando hay un nombre nuevo que guardar.
      guardar.hidden = true;
      campo.addEventListener('input', function () {
        guardar.hidden = campo.value.trim() === contexto.nombre;
      });
      campo.addEventListener('keydown', function (evento) {
        if (evento.key === 'Enter' && !guardar.hidden) { evento.preventDefault(); guardar.click(); }
      });
      guardar.addEventListener('click', function () {
        var nombre = campo.value.trim();
        if (!nombre) { avisar('Escriba un nombre.', true); return; }
        campo.original = nombre; // ya se manda: la lista puede repintarse con el nombre nuevo
        enviar({ tipo: 'contexto-renombrar', id: contexto.id, nombre: nombre });
      });
      acciones.appendChild(guardar);
      if (!contexto.principal) {
        var borrar = el('button', 'btn-mini', 'Borrar');
        borrar.type = 'button';
        borrar.disabled = soloLectura;
        var seguro = false;
        var cancelar = el('button', 'btn-mini', 'Cancelar');
        cancelar.type = 'button';
        cancelar.hidden = true;
        cancelar.addEventListener('click', function () {
          seguro = false;
          borrar.textContent = 'Borrar';
          borrar.classList.remove('is-danger');
          cancelar.hidden = true;
          avisar('');
        });
        borrar.addEventListener('click', function () {
          if (!seguro) {
            seguro = true;
            borrar.textContent = 'Confirmar borrado';
            borrar.classList.add('is-danger');
            cancelar.hidden = false;
            avisar('¿Borrar el perfil «' + contexto.nombre + '»? Se cierra su ventana y se borran sus cuentas, contraseñas, historial y marcadores. No se puede deshacer.', true);
            return;
          }
          enviar({ tipo: 'contexto-borrar', id: contexto.id });
        });
        acciones.appendChild(borrar);
        acciones.appendChild(cancelar);
      }
      fila.appendChild(acciones);
      listaContextos.appendChild(fila);
    });
  }

  function filaSitioDev(sitio, boton, rotulo, tipo, nota) {
    var fila = el('li', 'row');
    var texto = el('span', 'what');
    texto.appendChild(el('span', 'host', sitio));
    if (nota) { texto.appendChild(el('span', 'tag', nota)); }
    fila.appendChild(texto);
    var acciones = el('span', 'row-actions');
    var accion = el('button', 'btn-mini', boton);
    accion.type = 'button';
    accion.setAttribute('aria-label', rotulo + sitio);
    accion.addEventListener('click', function () {
      accion.disabled = true;
      enviar({ tipo: tipo, sitio: sitio });
    });
    acciones.appendChild(accion);
    fila.appendChild(acciones);
    return fila;
  }

  function pintarDesarrollo(dev) {
    dev = dev || {};
    devLocalhost.checked = !!dev.localhost;
    devExperimentales.checked = !!dev.experimentales;
    devCamara.checked = !!dev.camara_prueba;
    devSugeridos.textContent = '';
    (Array.isArray(dev.sugeridos) ? dev.sugeridos : []).forEach(function (sitio) {
      if (typeof sitio !== 'string') { return; }
      devSugeridos.appendChild(filaSitioDev(sitio, 'Agregar', 'Tratar como seguro ', 'desarrollo-sitio-agregar', 'Abierto en una pestaña'));
    });
    devSitios.textContent = '';
    var sitios = (Array.isArray(dev.sitios) ? dev.sitios : []).filter(function (s) { return typeof s === 'string'; });
    if (!sitios.length) {
      devSitios.appendChild(el('li', 'empty', 'Ningún sitio en la lista. Los sitios http de su red que tenga abiertos aparecen arriba para agregarlos con un clic.'));
    }
    sitios.forEach(function (sitio) {
      devSitios.appendChild(filaSitioDev(sitio, 'Quitar', 'Dejar de tratar como seguro ', 'desarrollo-sitio-quitar', ''));
    });
    devReinicio.hidden = !dev.reiniciar;
    devReiniciar.hidden = !dev.puede_reiniciar;
    devReiniciar.disabled = false;
    devReinicioTexto.textContent = dev.puede_reiniciar
      ? 'Hay cambios que se aplican al reiniciar TECNO NAV. Sus pestañas se vuelven a abrir.'
      : 'Hay cambios que se aplican al reiniciar TECNO NAV. Reinícielo desde la ventana principal.';
  }

  function pintar(datos) {
    if (!estado) { bloquear(false); avisar(''); }
    estado = datos;
    tema.value = datos.tema;
    smartscreen.checked = !!datos.smartscreen;
    actualizaciones.checked = !!datos.actualizaciones;
    actualizacionesPortatil.hidden = datos.actualizaciones_posibles !== false;
    pintarPredeterminado(datos.predeterminado === undefined ? null : datos.predeterminado);
    descargasCarpeta.textContent = datos.descargas_carpeta || 'La carpeta Descargas de Windows';
    descargasPreguntar.checked = !!datos.descargas_preguntar;
    pintarDesarrollo(datos.desarrollo);
    devPendiente = null;
    sinConsentimiento.hidden = !!datos.consentimiento;
    pintarSitios(datos.sitios_en_pausa || []);
    noche.checked = !!datos.noche;
    barraMarcadores.checked = !!datos.barra_marcadores;
    pintarSitiosClaros(datos.sitios_claros || []);
    llenar(memSuspender, PLAZOS_SUSPENDER, datos.suspender, formatoSegundos);
    llenar(memDescartar, PLAZOS_DESCARTAR, datos.descartar, formatoSegundos);
    llenar(memPestanas, PESTANAS, datos.pestanas, function (n) { return String(n); });
    if (!hayNombreSinGuardar()) { pintarContextos(datos.contextos || [], !!datos.solo_lectura); }
    nuevoContexto.disabled = !!datos.solo_lectura;
    crearContexto.disabled = !!datos.solo_lectura;
    document.getElementById('version').textContent = datos.version || '-';
    document.getElementById('motor').textContent = datos.motor
      ? 'WebView2 de Microsoft ' + datos.motor
      : 'WebView2 de Microsoft';
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'ajustes') {
      pintar(datos);
    } else if (datos.tipo === 'permisos') {
      pintarPermisos(Array.isArray(datos.entradas) ? datos.entradas : [],
        Array.isArray(datos.clases) ? datos.clases : []);
    } else if (datos.tipo === 'listo') {
      avisar('Listo. El cambio quedó guardado.');
      pedir();
      pedirPermisos();
    } else if (datos.tipo === 'error') {
      permisoCambiado = false;
      if (devPendiente !== null) { devNuevo.value = devPendiente; devPendiente = null; devNuevo.focus(); }
      avisar(String(datos.mensaje || 'No se pudo completar el cambio. Intente de nuevo.'), true);
      pedir();
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  tema.addEventListener('change', function () {
    enviar({ tipo: 'ajuste-tema', tema: tema.value });
  });

  noche.addEventListener('change', function () {
    enviar({ tipo: 'ajuste-noche', activo: noche.checked });
  });

  barraMarcadores.addEventListener('change', function () {
    enviar({ tipo: 'ajuste-barra-marcadores', activo: barraMarcadores.checked });
  });

  function enviarDesarrollo() {
    enviar({
      tipo: 'ajuste-desarrollo',
      localhost: devLocalhost.checked,
      experimentales: devExperimentales.checked,
      camara_prueba: devCamara.checked
    });
  }
  devLocalhost.addEventListener('change', enviarDesarrollo);
  devExperimentales.addEventListener('change', enviarDesarrollo);
  devCamara.addEventListener('change', enviarDesarrollo);
  function agregarSitioDev() {
    var sitio = devNuevo.value.trim();
    if (!sitio) { devNuevo.focus(); return; }
    devPendiente = sitio;
    devNuevo.value = '';
    enviar({ tipo: 'desarrollo-sitio-agregar', sitio: sitio });
  }
  devAgregar.addEventListener('click', agregarSitioDev);
  devNuevo.addEventListener('keydown', function (evento) {
    if (evento.key === 'Enter') { evento.preventDefault(); agregarSitioDev(); }
  });
  devReiniciar.addEventListener('click', function () {
    devReiniciar.disabled = true;
    devReinicioTexto.textContent = 'Reiniciando TECNO NAV...';
    enviar({ tipo: 'desarrollo-reiniciar' });
  });

  function enviarPrivacidad() {
    enviar({
      tipo: 'ajuste-privacidad',
      smartscreen: smartscreen.checked,
      actualizaciones: actualizaciones.checked
    });
  }
  smartscreen.addEventListener('change', enviarPrivacidad);
  actualizaciones.addEventListener('change', enviarPrivacidad);

  // Se elige en Windows: al volver a esta página se mira si cambió.
  var eligiendo = false;
  predeterminadoBoton.addEventListener('click', function () {
    eligiendo = true;
    enviar({ tipo: 'navegador-elegir' });
  });
  window.addEventListener('focus', function () {
    if (eligiendo) { pedir(); }
  });
  descargasCambiar.addEventListener('click', function () {
    enviar({ tipo: 'descargas-carpeta-elegir' });
  });
  descargasNormal.addEventListener('click', function () {
    enviar({ tipo: 'descargas-carpeta-normal' });
  });
  descargasPreguntar.addEventListener('change', function () {
    enviar({ tipo: 'ajuste-descargas-preguntar', activo: descargasPreguntar.checked });
  });

  function enviarMemoria() {
    var suspender = parseInt(memSuspender.value, 10);
    var descartar = parseInt(memDescartar.value, 10);
    var pestanas = parseInt(memPestanas.value, 10);
    if (!(suspender > 0 && descartar > 0 && pestanas > 0)) { return; }
    // Liberar la vista nunca puede ocurrir antes de suspender.
    if (descartar < suspender) { descartar = suspender; }
    enviar({ tipo: 'ajuste-memoria', pestanas: pestanas, suspender: suspender, descartar: descartar });
  }
  memSuspender.addEventListener('change', enviarMemoria);
  memDescartar.addEventListener('change', enviarMemoria);
  memPestanas.addEventListener('change', enviarMemoria);

  function crear() {
    var nombre = nuevoContexto.value.trim();
    if (!nombre) { avisar('Escriba un nombre para el perfil.', true); return; }
    enviar({ tipo: 'contexto-crear', nombre: nombre });
    nuevoContexto.value = '';
  }
  crearContexto.addEventListener('click', crear);
  nuevoContexto.addEventListener('keydown', function (evento) {
    if (evento.key === 'Enter') { evento.preventDefault(); crear(); }
  });

  bloquear(true);
  if (!webview) {
    avisar('Esta página solo funciona dentro de TECNO NAV.', true);
  } else {
    pedir();
  }
})();
