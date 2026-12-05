// Gestor de contraseñas. Pide el estado de la bóveda al navegador y pinta la pantalla que
// corresponde. La clave maestra y las contraseñas se envían una sola vez y el campo se vacía
// en el mismo instante; la contraseña de un elemento solo llega aquí tras reautenticar y se
// borra de la variable al ocultarla. Copiar lo hace Rust: la contraseña no viaja para eso.
// Todo se pinta con textContent. Sin red. La cuenta regresiva del código TOTP es el único
// temporizador y corre solo mientras el detalle está abierto y la página visible.
(function () {
  'use strict';

  var webview = window.chrome && window.chrome.webview;

  var PARTE_MAXIMA = 8000;          // Caracteres por parte del CSV (el puente corta en 64 KiB).
  var MAESTRA_MINIMA = 12;
  var PIN_MINIMO = 6;
  var PLAZOS = [1, 2, 5, 10, 15, 30, 60];

  var MOTIVOS = {
    sin_url: 'sin dirección del sitio',
    sin_contrasena: 'sin contraseña',
    origen_invalido: 'el sitio no es seguro ni está en su red local',
    campo_demasiado_largo: 'algún dato demasiado largo',
    texto_invalido: 'texto no válido',
    papelera: 'estaba en la papelera de Proton Pass',
    otro_tipo: 'no es un inicio de sesión (nota, tarjeta, alias o identidad)',
    passkey: 'llave de acceso (passkey) de un tipo que la bóveda no sabe usar o dañada',
    totp_invalido: 'código de dos pasos no válido (el acceso sí entró)',
    campo_oculto: 'campo propio oculto o de otro tipo (el acceso sí entró)'
  };
  var NIVELES = {
    debil: ['Débil', 1],
    aceptable: ['Aceptable', 2],
    fuerte: ['Fuerte', 3],
    muy_fuerte: ['Fuerte', 4]
  };

  function $(id) { return document.getElementById(id); }

  var mensaje = $('mensaje');
  var barra = $('barra');
  var pantallas = document.querySelectorAll('[data-pantalla]');

  // La lista, el detalle y la edición comparten una vista: la lista sigue a la izquierda.
  var EN_TRABAJO = { lista: true, detalle: true, editar: true };
  var SECCIONES = { lista: 'ir-lista', detalle: 'ir-lista', editar: 'ir-lista',
    importar: 'ir-importar', exportar: 'ir-exportar', ajustes: 'ir-ajustes' };

  var estadoBoveda = null;     // Última respuesta de 'boveda-estado'.
  var pantalla = 'cargando';   // La que se ve.
  var alAbrir = (location.hash || '').slice(1); // Sección pedida por la dirección (#importar).
  var elementos = [];          // Resúmenes de la lista.
  var actual = null;           // Elemento abierto (sin contraseña).
  var editando = false;        // Editar o crear.
  var conMaestra = false;      // La persona prefirió la clave maestra aunque el PIN sirva.
  var reveladaTexto = null;    // Contraseña revelada, solo mientras se ve.
  var ocupado = false;         // Una acción espera su respuesta.
  var alListo = null;          // Qué hacer cuando llegue 'listo'.
  var destinoMedidor = null;   // 'crear' o 'editar': de quién es la fortaleza que llega.
  var bloqueosAparte = 0;      // «Bloquear ahora» enviados mientras otra acción esperaba.
  var medidorEnVuelo = false;
  var medidorPendiente = null;
  var enlaceExport = null;     // URL del blob del CSV exportado.
  var totp = { id: 0, restantes: 0, reloj: 0, pidiendo: false };
  var copiando = '';           // Campo que se pidió copiar y espera su respuesta.

  // Claves nuevas: cada campo, su botón Mostrar/Ocultar, su ayuda viva y su error propio.
  var CLAVES = {
    crear: { campo: 'crear-maestra', ver: 'crear-ver', ayuda: 'crear-ayuda', error: 'crear-error' },
    crear2: { campo: 'crear-maestra2', ver: 'crear-ver2', error: 'crear-error2', par: 'crear' },
    cambiar: { campo: 'c-nueva', ver: 'c-ver', ayuda: 'c-ayuda', error: 'c-error' },
    cambiar2: { campo: 'c-nueva2', ver: 'c-ver2', error: 'c-error2', par: 'cambiar' }
  };
  var COPIAS = {
    usuario: ['d-copiar-usuario-texto', 'Copiar usuario', 'Copiado'],
    contrasena: ['d-copiar-contrasena-texto', 'Copiar contraseña', 'Copiada'],
    totp: ['d-copiar-totp-texto', 'Copiar código', 'Copiado']
  };

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function el(nombre, clase, texto) {
    var nodo = document.createElement(nombre);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  // Nombre visible del proveedor según su código. Un código desconocido no se muestra.
  var PROVEEDORES = {
    google: 'Google', microsoft: 'Microsoft', apple: 'Apple', facebook: 'Facebook', github: 'GitHub'
  };
  function nombreProveedor(codigo) {
    return Object.prototype.hasOwnProperty.call(PROVEEDORES, codigo) ? PROVEEDORES[codigo] : '';
  }
  function textoProveedor(codigo) {
    var nombre = nombreProveedor(codigo);
    return nombre ? 'Entra con ' + nombre : '';
  }

  // `breve`: el aviso se va solo (lo hace la hoja de estilos). Los errores y los avisos largos se
  // quedan hasta la próxima acción o hasta que la persona pulsa encima.
  function avisar(texto, error, breve) {
    mensaje.classList.remove('is-brief');
    mensaje.textContent = texto || '';
    mensaje.classList.toggle('is-error', !!error);
    if (texto && breve) {
      void mensaje.offsetWidth;
      mensaje.classList.add('is-brief');
    }
  }
  mensaje.addEventListener('click', function () { avisar(''); });

  // Sitio sin el esquema, para leerlo de un vistazo.
  function sitio(origen) { return String(origen || '').replace(/^[a-z]+:\/\//i, ''); }
  function sinCifrar(origen) { return /^[a-z]*[^s]:\/\//i.test(String(origen || '')); }

  // Envía una acción que espera respuesta. Una a la vez.
  function pedir(objeto, siListo) {
    if (ocupado) { return false; }
    ocupado = true;
    alListo = siListo || null;
    avisar('');
    enviar(objeto);
    return true;
  }

  function pedirEstado() { enviar({ tipo: 'boveda-estado' }); }
  function pedirLista() { enviar({ tipo: 'boveda-listar' }); }

  // Lee un campo secreto y lo vacía de inmediato.
  function tomar(campo) {
    var valor = campo.value;
    campo.value = '';
    return valor;
  }

  // Una sola lista de campos secretos: todos los input type=password de la página (las claves
  // maestras de cada pantalla, la clave nueva y su repetición, el código de la hoja, la
  // contraseña y el secreto TOTP del editor) y la contraseña del editor aunque se esté viendo
  // como texto. Se vacía al cambiar de pantalla y al bloquear (G11B-09).
  function vaciarSecretos() {
    var campos = document.querySelectorAll('input[type="password"], #e-contrasena, #crear-maestra, #crear-maestra2, #c-nueva, #c-nueva2');
    for (var i = 0; i < campos.length; i++) { campos[i].value = ''; }
  }

  function vaciar(ids) {
    ids.forEach(function (id) {
      var campo = $(id);
      if (campo.type === 'checkbox') { campo.checked = false; } else { campo.value = ''; }
    });
  }

  // ---------- Claves nuevas ----------

  function ponerError(cfg, texto) {
    var campo = $(cfg.campo);
    var error = $(cfg.error);
    error.textContent = texto || '';
    error.hidden = !texto;
    if (texto) { campo.setAttribute('aria-invalid', 'true'); } else { campo.removeAttribute('aria-invalid'); }
  }

  // Cuántos caracteres le faltan a la clave nueva.
  function pintarContador(cfg) {
    var n = $(cfg.campo).value.length;
    var texto = 'Mínimo ' + MAESTRA_MINIMA + ' caracteres.';
    if (n > 0 && n < MAESTRA_MINIMA) {
      var faltan = MAESTRA_MINIMA - n;
      texto = faltan === 1 ? 'Le falta 1 carácter' : 'Le faltan ' + faltan + ' caracteres';
    } else if (n >= MAESTRA_MINIMA) {
      texto = 'Bien: ' + MAESTRA_MINIMA + ' caracteres o más';
    }
    $(cfg.ayuda).textContent = texto;
  }

  // La repetición avisa apenas difiere de la primera, pero solo si ya tiene algo escrito.
  function pintarCoincidencia(cfg) {
    var v = $(cfg.campo).value;
    ponerError(cfg, v && v !== $(CLAVES[cfg.par].campo).value ? 'Las dos claves no coinciden' : '');
  }

  function fallaEn(cfg, texto) {
    ponerError(cfg, texto);
    avisar(texto, true);
    $(cfg.campo).focus();
  }

  // Las claves nuevas vuelven a verse como puntos, sin errores ni contadores.
  function reiniciarClaves() {
    Object.keys(CLAVES).forEach(function (k) {
      var cfg = CLAVES[k];
      $(cfg.campo).type = 'password';
      $(cfg.ver).textContent = 'Mostrar';
      $(cfg.ver).setAttribute('aria-pressed', 'false');
      ponerError(cfg, '');
      if (cfg.ayuda) { pintarContador(cfg); }
    });
    $('crear-entendi-error').hidden = true;
    $('crear-entendi-error').textContent = '';
    $('crear-entendi').removeAttribute('aria-invalid');
  }

  function alternarVer(cfg) {
    var campo = $(cfg.campo);
    var oculta = campo.type === 'password';
    campo.type = oculta ? 'text' : 'password';
    $(cfg.ver).textContent = oculta ? 'Ocultar' : 'Mostrar';
    $(cfg.ver).setAttribute('aria-pressed', oculta ? 'true' : 'false');
  }

  Object.keys(CLAVES).forEach(function (k) {
    var cfg = CLAVES[k];
    $(cfg.ver).addEventListener('click', function () { alternarVer(cfg); });
    $(cfg.campo).addEventListener('input', function () {
      if (cfg.par) {
        pintarCoincidencia(cfg);
      } else {
        pintarContador(cfg);
        ponerError(cfg, '');
        var otra = CLAVES[k + '2'];
        if ($(otra.campo).value) { pintarCoincidencia(otra); }
      }
    });
  });

  // Los botones de copiar vuelven a su texto.
  function reiniciarCopias() {
    copiando = '';
    Object.keys(COPIAS).forEach(function (c) { $(COPIAS[c][0]).textContent = COPIAS[c][1]; });
  }

  // ---------- Pantallas ----------

  function detenerTotp() {
    if (totp.reloj) { window.clearInterval(totp.reloj); totp.reloj = 0; }
    totp.id = 0;
    totp.pidiendo = false;
    $('d-totp').textContent = '';
    $('d-totp-seg').textContent = '';
  }

  function ocultarContrasena() {
    reveladaTexto = null;
    $('d-contrasena').textContent = '••••••••••••';
    $('d-mostrar-texto').textContent = 'Mostrar';
    $('f-revelar').hidden = true;
    vaciarSecretos();
  }

  function liberarExport() {
    if (enlaceExport) {
      URL.revokeObjectURL(enlaceExport);
      enlaceExport = null;
    }
    $('x-enlace').setAttribute('href', '#');
    $('x-resultado').hidden = true;
  }

  // Muestra una sola pantalla y borra lo sensible de las demás.
  function mostrar(nombre) {
    detenerTotp();
    ocultarContrasena();
    liberarExport();
    conMaestra = false;
    reiniciarClaves();
    reiniciarCopias();
    pintarClaves();
    cerrarPin();
    $('d-confirmar').hidden = true;
    $('m-confirmar').hidden = true;
    pantalla = nombre;
    for (var i = 0; i < pantallas.length; i++) {
      var suya = pantallas[i].getAttribute('data-pantalla');
      pantallas[i].hidden = !(suya === nombre ||
        (suya === 'lista' && EN_TRABAJO[nombre]) || (suya === 'vacio' && nombre === 'lista'));
    }
    $('trabajo').hidden = !EN_TRABAJO[nombre];
    // En ventanas angostas solo cabe una de las dos columnas.
    $('trabajo').classList.toggle('is-open', nombre === 'detalle' || nombre === 'editar');
    $('trabajo').classList.toggle('is-editing', nombre === 'editar');
    medidorPendiente = null;
    pintarBarra();
    if (nombre === 'lista') { actual = null; }
    marcarFila();
  }

  function pintarBarra() {
    var abierta = !!estadoBoveda && estadoBoveda.estado === 'abierta';
    // Sin bóveda abierta solo queda "Ajustes del gestor" (borrado de lo que guardó el motor).
    ['ir-lista', 'ir-nuevo', 'ir-importar', 'ir-exportar', 'bloquear-ahora'].forEach(function (id) {
      $(id).hidden = !abierta;
    });
    if (pantalla === 'hoja') { $('bloquear-ahora').hidden = true; }
    barra.hidden = pantalla === 'cargando' || pantalla === 'hoja' || !estadoBoveda;
    ['ir-lista', 'ir-importar', 'ir-exportar', 'ir-ajustes'].forEach(function (id) {
      if (SECCIONES[pantalla] === id) {
        $(id).setAttribute('aria-current', 'true');
      } else {
        $(id).removeAttribute('aria-current');
      }
    });
    pintarEncabezado(abierta);
  }

  // El título es el dato: cuántas contraseñas hay.
  function pintarEncabezado(abierta) {
    var h = $('encabezado');
    h.textContent = '';
    if (!abierta || !elementos.length) {
      h.textContent = 'Contraseñas';
      return;
    }
    h.appendChild(el('span', 'mk-num', elementos.length.toLocaleString('es-CO')));
    h.appendChild(document.createTextNode(' '));
    h.appendChild(el('em', '', elementos.length === 1 ? 'contraseña' : 'contraseñas'));
  }

  // Borra todo lo que la página guarda de la bóveda (al bloquear o perder el acceso).
  function limpiarTodo() {
    elementos = [];
    actual = null;
    medidorPendiente = null;
    $('lista').textContent = '';
    $('d-titulo').textContent = 'Elemento';
    $('e-titulo').textContent = 'Contraseña nueva';
    ['d-origen', 'd-usuario', 'd-proveedor', 'd-notas'].forEach(function (id) { $(id).textContent = ''; });
    $('d-origen').setAttribute('href', '#');
    vaciar(['e-nombre', 'e-origen', 'e-usuario', 'e-notas', 'buscar']);
    vaciarSecretos();
    $('hoja-codigo').textContent = '';
  }

  function rutear(antes) {
    var e = estadoBoveda;
    if (!e) { return; }
    if (e.estado === 'sin_boveda' || e.estado === 'bloqueada') {
      limpiarTodo();
      // Quien cambia un ajuste con la bóveda cerrada se queda en los ajustes.
      var sigue = pantalla === 'ajustes' && antes === e.estado;
      mostrar(sigue ? 'ajustes' : (e.estado === 'sin_boveda' ? 'crear' : 'desbloquear'));
      var campo = e.estado === 'sin_boveda' ? $('crear-maestra') : $('desb-maestra');
      if (!sigue) { pintarClaves(); campo.focus(); }
    } else if (SECCIONES[pantalla]) {
      pintarBarra();
    } else if (alAbrir === 'importar' || alAbrir === 'ajustes') {
      mostrar(alAbrir);
      alAbrir = '';
      pedirLista();
    } else {
      mostrar('lista');
      pedirLista();
    }
    pintarAjustes();
  }

  // ---------- PIN o clave maestra ----------

  function conPin() { return !!estadoBoveda && estadoBoveda.pin_listo === true && !conMaestra; }

  function pintarClaves() {
    var pin = conPin();
    var puesto = !!estadoBoveda && estadoBoveda.pin_puesto === true;
    var listo = !!estadoBoveda && estadoBoveda.pin_listo === true;
    $('desb-texto').textContent = pin ? 'Escriba su PIN para ver sus contraseñas.'
      : (puesto && !listo
        ? 'Escriba su clave maestra. Mientras TECNO NAV siga abierto, después bastará su PIN.'
        : 'Escriba su clave maestra para ver sus contraseñas.');
    $('desb-rotulo').textContent = pin ? 'PIN' : 'Clave maestra';
    $('usar-hoja').hidden = pin;
    $('rev-rotulo').textContent = pin ? 'Escriba su PIN para mostrarla' : 'Escriba su clave maestra para mostrarla';
    ['usar-clave', 'rev-clave'].forEach(function (id) {
      $(id).hidden = !listo;
      $(id).textContent = pin ? 'Usar la clave maestra' : 'Usar el PIN';
    });
  }

  function cambiarClave(campo) {
    conMaestra = !conMaestra;
    pintarClaves();
    vaciar([campo]);
    avisar('');
    $(campo).focus();
  }

  // ---------- Lista ----------

  function nombreDe(x) { return x.titulo || sitio(x.origen); }
  // Para comparar el nombre con el sitio: sin www., sin mayúsculas ni barra final.
  function llano(texto) { return String(texto || '').trim().toLowerCase().replace(/^www\./, '').replace(/\/+$/, ''); }

  function pintarLista() {
    var lista = $('lista');
    var texto = $('buscar').value.trim().toLowerCase();
    lista.textContent = '';
    $('vacio-texto').textContent = elementos.length
      ? 'Elija una contraseña de la lista para verla, copiarla o cambiarla.'
      : 'Pulse Nueva para guardar la primera, o traiga las suyas desde Importar.';
    var vistos = elementos.filter(function (x) {
      if (!texto) { return true; }
      return (x.titulo + ' ' + x.usuario + ' ' + x.origen).toLowerCase().indexOf(texto) >= 0;
    });
    if (!vistos.length) {
      lista.appendChild(el('li', 'empty', elementos.length
        ? 'Ninguna contraseña coincide con la búsqueda.'
        : 'Aún no hay contraseñas. Pulse Nueva o traiga las suyas desde Importar.'));
      return;
    }
    vistos.sort(function (a, b) {
      return nombreDe(a).localeCompare(nombreDe(b), 'es', { sensitivity: 'base', numeric: true });
    });
    vistos.forEach(function (x) {
      var fila = el('li');
      var abrir = el('button', 'v-row');
      abrir.type = 'button';
      abrir.setAttribute('data-id', String(x.id));
      var nombre = nombreDe(x);
      var inicial = el('span', 'v-tile', nombre.trim().charAt(0).toUpperCase() || '·');
      inicial.setAttribute('aria-hidden', 'true');
      abrir.appendChild(inicial);
      var que = el('span', 'v-row-text');
      que.appendChild(el('span', 'v-row-name', nombre));
      var entra = x.passkey ? 'Llave de acceso' : textoProveedor(x.proveedor);
      var quien = x.usuario && entra ? x.usuario + ' · ' + entra : (x.usuario || entra);
      if (quien) { que.appendChild(el('span', 'v-row-user', quien)); }
      if (llano(nombre) !== llano(sitio(x.origen))) { que.appendChild(el('span', 'v-row-site', sitio(x.origen))); }
      abrir.appendChild(que);
      abrir.addEventListener('click', function () {
        enviar({ tipo: 'boveda-ver', id: x.id });
      });
      fila.appendChild(abrir);
      lista.appendChild(fila);
    });
    marcarFila();
  }

  // Señala en la lista la contraseña abierta.
  function marcarFila() {
    var abierta = actual && pantalla !== 'lista' ? String(actual.id) : '';
    var filas = $('lista').querySelectorAll('.v-row');
    for (var i = 0; i < filas.length; i++) {
      var esta = filas[i].getAttribute('data-id') === abierta;
      filas[i].classList.toggle('is-active', esta);
      if (esta) { filas[i].setAttribute('aria-current', 'true'); } else { filas[i].removeAttribute('aria-current'); }
    }
  }

  // Flechas arriba y abajo: de una fila a otra, y entre la búsqueda y la primera.
  $('p-lista').addEventListener('keydown', function (evento) {
    if (evento.key !== 'ArrowDown' && evento.key !== 'ArrowUp') { return; }
    var filas = Array.prototype.slice.call($('lista').querySelectorAll('.v-row'));
    if (!filas.length) { return; }
    var i = filas.indexOf(document.activeElement);
    if (i < 0 && (evento.key === 'ArrowUp' || document.activeElement !== $('buscar'))) { return; }
    evento.preventDefault();
    i += evento.key === 'ArrowDown' ? 1 : -1;
    if (i < 0) { $('buscar').focus(); return; }
    if (i < filas.length) { filas[i].focus(); }
  });

  // ---------- Detalle ----------

  function pintarDetalle(d) {
    actual = d;
    mostrar('detalle');
    $('d-titulo').textContent = d.titulo || sitio(d.origen);
    pintarSitio(String(d.origen));
    $('d-usuario').textContent = d.usuario;
    var entra = textoProveedor(d.proveedor);
    var conContrasena = d.tiene_contrasena !== false;
    $('d-proveedor-fila').hidden = !entra;
    $('d-proveedor').textContent = entra;
    $('d-passkey-fila').hidden = d.tiene_passkey !== true;
    $('d-usuario-fila').hidden = !d.usuario;
    $('d-contrasena-fila').hidden = !conContrasena;
    $('d-notas').textContent = d.notas || '';
    $('d-notas-fila').hidden = !d.notas;
    $('d-totp-fila').hidden = !d.tiene_totp;
    if (d.tiene_totp) { pedirTotp(d.id); }
    marcarFila();
  }

  // El sitio es un enlace solo si es una dirección web.
  function pintarSitio(origen) {
    var enlace = $('d-origen');
    enlace.textContent = sitio(origen);
    var web = false;
    try { web = /^ht{2}ps?:$/.test(new URL(origen).protocol); } catch (e) { web = false; }
    if (web) { enlace.setAttribute('href', origen); } else { enlace.removeAttribute('href'); }
    $('d-local').hidden = !sinCifrar(origen);
  }

  // ---------- TOTP: la cuenta regresiva corre solo con el detalle abierto ----------

  function pedirTotp(id) {
    totp.id = id;
    totp.pidiendo = true;
    enviar({ tipo: 'boveda-totp', id: id });
  }

  function latido() {
    if (!totp.id || document.hidden) { return; }
    totp.restantes = Math.max(0, totp.restantes - 1);
    $('d-totp-seg').textContent = totp.restantes + ' s';
    if (totp.restantes <= 0 && !totp.pidiendo) { pedirTotp(totp.id); }
  }

  function alCodigoTotp(d) {
    if (!actual || d.id !== actual.id || totp.id !== d.id) { return; }
    totp.pidiendo = false;
    totp.restantes = Number(d.restantes) || 0;
    var codigo = String(d.codigo);
    $('d-totp').textContent = codigo.length > 3
      ? codigo.slice(0, Math.ceil(codigo.length / 2)) + ' ' + codigo.slice(Math.ceil(codigo.length / 2))
      : codigo;
    $('d-totp-seg').textContent = totp.restantes + ' s';
    if (!totp.reloj) { totp.reloj = window.setInterval(latido, 1000); }
  }

  // Con la página oculta no corre ni el reloj; al volver se pide un código fresco.
  document.addEventListener('visibilitychange', function () {
    if (document.hidden) {
      if (totp.reloj) { window.clearInterval(totp.reloj); totp.reloj = 0; }
    } else if (totp.id && !totp.pidiendo) {
      pedirTotp(totp.id);
    }
  });

  // ---------- Fortaleza ----------

  function medir(destino, valor) {
    if (!valor) { pintarMedidor(destino, null); return; }
    if (medidorEnVuelo) { medidorPendiente = { destino: destino, valor: valor }; return; }
    medidorEnVuelo = true;
    destinoMedidor = destino;
    enviar({ tipo: 'boveda-fortaleza', contrasena: valor });
  }

  function pintarMedidor(destino, datos) {
    var medidor = $(destino === 'crear' ? 'crear-medidor' : 'e-medidor');
    var texto = $(destino === 'crear' ? 'crear-medidor-texto' : 'e-medidor-texto');
    var nivel = datos && NIVELES[datos.nivel];
    medidor.value = nivel ? nivel[1] : 0;
    texto.textContent = nivel ? nivel[0] : '';
  }

  function alFortaleza(datos) {
    medidorEnVuelo = false;
    pintarMedidor(destinoMedidor, datos);
    if (medidorPendiente) {
      var p = medidorPendiente;
      medidorPendiente = null;
      medir(p.destino, p.valor);
    }
  }

  // ---------- Respuestas ----------

  function alError(d) {
    var tuvoPendiente = ocupado;
    ocupado = false;
    bloqueosAparte = 0;
    alListo = null;
    copiando = '';
    medidorEnVuelo = false;
    medidorPendiente = null;
    if (totp.pidiendo) { totp.pidiendo = false; }
    $('i-boton').disabled = false;
    avisar(String(d.mensaje || 'No se pudo completar la acción.'), true);
    pintarAjustes();
    if (d.codigo === 'bloqueada' || d.codigo === 'sin_boveda' || d.codigo === 'pin_no_disponible') { pedirEstado(); }
    return tuvoPendiente;
  }

  function alResponder(evento) {
    var d = evento.data;
    if (!d || typeof d !== 'object') { return; }
    switch (d.tipo) {
      case 'boveda-estado': {
        var antes = estadoBoveda && estadoBoveda.estado;
        estadoBoveda = d;
        ocupado = false;
        rutear(antes);
        break;
      }
      case 'boveda-lista':
        ocupado = false;
        elementos = Array.isArray(d.items) ? d.items : [];
        if (pantalla === 'lista' || pantalla === 'cargando') { mostrar('lista'); }
        pintarLista();
        pintarBarra();
        break;
      case 'boveda-elemento':
        ocupado = false;
        pintarDetalle(d);
        break;
      case 'boveda-contrasena':
        ocupado = false;
        if (actual && d.id === actual.id) {
          reveladaTexto = String(d.contrasena);
          $('d-contrasena').textContent = reveladaTexto;
          $('d-mostrar-texto').textContent = 'Ocultar';
          $('f-revelar').hidden = true;
        }
        break;
      case 'boveda-hoja':
        ocupado = false;
        alListo = null;
        mostrar('hoja');
        $('hoja-codigo').textContent = String(d.hoja);
        break;
      case 'boveda-importado':
        ocupado = false;
        pintarImportacion(d);
        break;
      case 'boveda-exportado':
        ocupado = false;
        ofrecerDescarga(d);
        break;
      case 'boveda-totp':
        alCodigoTotp(d);
        break;
      case 'boveda-copiado':
        ocupado = false;
        if (copiando && COPIAS[copiando]) { $(COPIAS[copiando][0]).textContent = COPIAS[copiando][2]; }
        copiando = '';
        avisar('Copiado' + (d.limpia_en_s ? '. Se borrará del portapapeles en ' + d.limpia_en_s + ' segundos.' : '.'), false, true);
        break;
      case 'boveda-generada':
        ocupado = false;
        $('e-contrasena').value = String(d.contrasena);
        medir('editar', $('e-contrasena').value);
        break;
      case 'boveda-fortaleza':
        alFortaleza(d);
        break;
      case 'boveda-error':
        alError(d);
        break;
      case 'listo': {
        if (bloqueosAparte > 0) {
          // Es la respuesta de un «Bloquear ahora» enviado aparte: se pide el estado y la acción
          // que esperaba sigue esperando lo suyo.
          bloqueosAparte -= 1;
          pedirEstado();
          break;
        }
        ocupado = false;
        var cb = alListo;
        alListo = null;
        if (cb) { cb(); }
        break;
      }
      case 'error':
        ocupado = false;
        bloqueosAparte = 0;
        alListo = null;
        avisar(String(d.mensaje || 'No se pudo completar la acción.'), true);
        pintarAjustes();
        break;
      default:
        break;
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  // ---------- Crear ----------

  $('f-crear').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var a = $('crear-maestra').value;
    var b = $('crear-maestra2').value;
    if (a.length < MAESTRA_MINIMA) { fallaEn(CLAVES.crear, 'La clave maestra debe tener al menos 12 caracteres.'); return; }
    if (a !== b) { fallaEn(CLAVES.crear2, 'Las dos claves no coinciden'); return; }
    if (!$('crear-entendi').checked) {
      var aviso = 'Marque la casilla para confirmar que entendió.';
      $('crear-entendi-error').textContent = aviso;
      $('crear-entendi-error').hidden = false;
      $('crear-entendi').setAttribute('aria-invalid', 'true');
      avisar(aviso, true);
      $('crear-entendi').focus();
      return;
    }
    var conHoja = $('crear-hoja').checked;
    var maestra = tomar($('crear-maestra'));
    $('crear-maestra2').value = '';
    reiniciarClaves();
    pintarMedidor('crear', null);
    if (pedir({ tipo: 'boveda-crear', maestra: maestra, con_hoja: conHoja }, function () {
      $('crear-entendi').checked = false;
      $('crear-hoja').checked = true;
      pedirEstado();
    })) { maestra = null; }
  });

  // La clave maestra no viaja en cada tecla: se borra el medidor al escribir y se mide una sola
  // vez cuando la persona sale del campo (G11-02).
  $('crear-maestra').addEventListener('input', function () {
    pintarMedidor('crear', null);
  });
  $('crear-entendi').addEventListener('change', function () {
    $('crear-entendi-error').hidden = true;
    $('crear-entendi').removeAttribute('aria-invalid');
  });
  $('crear-maestra').addEventListener('change', function () {
    medir('crear', $('crear-maestra').value);
  });

  $('hoja-imprimir').addEventListener('click', function () { window.print(); });
  $('a-volver').addEventListener('click', function () {
    pantalla = 'cargando';
    avisar('');
    rutear();
  });

  $('hoja-listo').addEventListener('click', function () {
    $('hoja-codigo').textContent = '';
    pantalla = 'cargando';
    pedirEstado();
  });

  // ---------- Desbloquear ----------

  $('f-desbloquear').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('desb-maestra');
    if (!campo.value) { avisar(conPin() ? 'Escriba su PIN.' : 'Escriba su clave maestra.', true); return; }
    pedir(conPin()
      ? { tipo: 'boveda-desbloquear-pin', pin: tomar(campo) }
      : { tipo: 'boveda-desbloquear', maestra: tomar(campo) }, pedirEstado);
  });
  $('usar-clave').addEventListener('click', function () { cambiarClave('desb-maestra'); });
  $('rev-clave').addEventListener('click', function () { cambiarClave('rev-maestra'); });

  $('f-desbloquear-hoja').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('desb-codigo');
    if (!campo.value.trim()) { avisar('Escriba el código de su hoja de recuperación.', true); return; }
    pedir({ tipo: 'boveda-desbloquear-hoja', codigo: tomar(campo).trim() }, pedirEstado);
  });

  $('usar-hoja').addEventListener('click', function () {
    $('f-desbloquear').hidden = true;
    $('f-desbloquear-hoja').hidden = false;
    avisar('');
  });
  $('usar-maestra').addEventListener('click', function () {
    $('f-desbloquear').hidden = false;
    $('f-desbloquear-hoja').hidden = true;
    vaciar(['desb-codigo']);
    avisar('');
  });

  // ---------- Barra ----------

  $('ir-lista').addEventListener('click', function () { mostrar('lista'); pedirLista(); });
  $('ir-nuevo').addEventListener('click', function () { abrirEditor(null); });
  $('ir-importar').addEventListener('click', function () {
    mostrar('importar');
    $('i-resultado').hidden = true;
    avisar('');
  });
  $('ir-exportar').addEventListener('click', function () { mostrar('exportar'); avisar(''); });
  $('ir-ajustes').addEventListener('click', function () { mostrar('ajustes'); avisar(''); pintarAjustes(); });
  // «Cerrar la bóveda» sale siempre, aunque haya otra acción esperando respuesta (si pasara por
  // `pedir`, un pedido pendiente lo dejaría sin enviar). La pantalla se vacía cuando llega el
  // estado «bloqueada» (`rutear`), no antes (G11B-03).
  $('bloquear-ahora').addEventListener('click', function () {
    // El aviso anterior («Guardado.») no debe quedar en la pantalla de desbloqueo.
    avisar('');
    if (ocupado) {
      bloqueosAparte += 1;
    } else {
      ocupado = true;
      alListo = pedirEstado;
    }
    enviar({ tipo: 'boveda-bloquear' });
  });

  $('buscar').addEventListener('input', pintarLista);

  // ---------- Detalle: acciones ----------

  $('d-volver').addEventListener('click', function () { mostrar('lista'); pedirLista(); });

  $('d-mostrar').addEventListener('click', function () {
    if (reveladaTexto !== null) { ocultarContrasena(); return; }
    $('f-revelar').hidden = false;
    $('rev-maestra').focus();
  });
  $('rev-cancelar').addEventListener('click', function () {
    $('f-revelar').hidden = true;
    vaciar(['rev-maestra']);
  });
  $('f-revelar').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('rev-maestra');
    if (!actual || !campo.value) { return; }
    pedir(conPin()
      ? { tipo: 'boveda-revelar-pin', id: actual.id, pin: tomar(campo) }
      : { tipo: 'boveda-revelar', id: actual.id, maestra: tomar(campo) });
  });

  // Una contraseña revelada que se selecciona y se copia con Ctrl+C saldría sin las marcas que
  // la excluyen del historial del portapapeles y nadie la vaciaría. Se corta y se pide usar el
  // botón Copiar, que la copia desde Rust y la vacía a los 30 s (G11-15).
  document.addEventListener('copy', function (evento) {
    if (reveladaTexto === null) { return; }
    var seleccion = window.getSelection ? window.getSelection() : null;
    if (seleccion && !seleccion.isCollapsed && seleccion.containsNode($('d-contrasena'), true)) {
      evento.preventDefault();
      avisar('Use el botón «Copiar contraseña»: así el portapapeles se vacía solo.', true);
    }
  });

  function copiar(campo) {
    if (!actual) { return; }
    reiniciarCopias();
    if (pedir({ tipo: 'boveda-copiar', id: actual.id, campo: campo })) { copiando = campo; }
  }
  $('d-copiar-usuario').addEventListener('click', function () { copiar('usuario'); });
  $('d-copiar-contrasena').addEventListener('click', function () { copiar('contrasena'); });
  $('d-copiar-totp').addEventListener('click', function () { copiar('totp'); });

  $('d-borrar').addEventListener('click', function () { $('d-confirmar').hidden = false; });
  $('d-borrar-no').addEventListener('click', function () { $('d-confirmar').hidden = true; });
  $('d-borrar-si').addEventListener('click', function () {
    if (!actual) { return; }
    pedir({ tipo: 'boveda-elemento-borrar', id: actual.id }, function () {
      avisar('Contraseña borrada.', false, true);
      mostrar('lista');
      pedirLista();
    });
  });
  $('d-editar').addEventListener('click', function () { abrirEditor(actual); });

  // ---------- Nuevo y editar ----------

  function abrirEditor(item) {
    editando = !!item;
    var guardado = item;
    mostrar('editar');
    actual = guardado;
    $('e-titulo').textContent = item ? 'Editar ' + (item.titulo || sitio(item.origen)) : 'Contraseña nueva';
    $('e-origen-ayuda').hidden = !item || item.tiene_contrasena === false;
    $('e-nombre').value = item ? item.titulo : '';
    $('e-origen').value = item ? item.origen : '';
    var conPasskey = !!item && item.tiene_passkey === true;
    $('e-origen').readOnly = conPasskey;
    $('e-passkey-ayuda').hidden = !conPasskey;
    $('e-usuario').value = item ? item.usuario : '';
    $('e-notas').value = item ? item.notas : '';
    vaciar(['e-contrasena', 'e-totp', 'e-totp-quitar']);
    $('e-contrasena-ayuda').hidden = !item || item.tiene_contrasena === false;
    $('e-totp-quitar-fila').hidden = !(item && item.tiene_totp);
    $('e-ver').checked = false;
    $('e-contrasena').type = 'password';
    pintarMedidor('editar', null);
    $('e-totp-caja').open = false;
    avisar('');
    marcarFila();
    $(item ? 'e-nombre' : 'e-origen').focus();
  }

  $('e-ver').addEventListener('change', function () {
    $('e-contrasena').type = $('e-ver').checked ? 'text' : 'password';
  });
  $('e-contrasena').addEventListener('input', function () { medir('editar', $('e-contrasena').value); });
  $('e-cancelar').addEventListener('click', function () {
    vaciar(['e-contrasena', 'e-totp']);
    if (editando && actual) { enviar({ tipo: 'boveda-ver', id: actual.id }); } else { mostrar('lista'); pedirLista(); }
  });

  $('g-generar').addEventListener('click', function () {
    var largo = Math.floor(Number($('g-largo').value));
    if (!(largo >= 8 && largo <= 128)) { avisar('El largo debe estar entre 8 y 128 caracteres.', true); return; }
    if (!($('g-may').checked || $('g-min').checked || $('g-dig').checked || $('g-sim').checked)) {
      avisar('Elija al menos un tipo de carácter.', true);
      return;
    }
    pedir({
      tipo: 'boveda-generar', largo: largo,
      mayusculas: $('g-may').checked, minusculas: $('g-min').checked,
      digitos: $('g-dig').checked, simbolos: $('g-sim').checked,
      excluir_confusos: $('g-conf').checked
    });
  });

  $('f-editar').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var origen = $('e-origen').value.trim();
    if (!origen) { avisar('Escriba el sitio.', true); $('e-origen').focus(); return; }
    var titulo = $('e-nombre').value.trim() || sitio(origen).split('/')[0].slice(0, 128);
    var contrasena = $('e-contrasena').value;
    var sinContrasena = editando && actual && actual.tiene_contrasena === false;
    if (!editando && !contrasena) { avisar('Escriba o genere una contraseña.', true); return; }
    // El sitio cambió y no se escribió la contraseña: Rust lo rechaza (G11-13); se avisa antes.
    if (editando && !contrasena && !sinContrasena && actual && actual.origen &&
        origen.replace(/\/+$/, '').toLowerCase() !== String(actual.origen).replace(/\/+$/, '').toLowerCase() &&
        /^[a-z][a-z0-9+.-]*:\/\//i.test(origen)) {
      var tiene = String(actual.origen).toLowerCase();
      var nuevo = origen.toLowerCase();
      if (nuevo.indexOf(tiene) !== 0) {
        avisar('Si cambia el sitio, escriba también la contraseña.', true);
        return;
      }
    }
    var datos = {
      titulo: titulo, origen: origen, usuario: $('e-usuario').value, notas: $('e-notas').value
    };
    var secretoTotp = $('e-totp').value.trim();
    var msg;
    if (editando) {
      msg = {
        tipo: 'boveda-elemento-editar', id: actual.id,
        titulo: datos.titulo, origen: datos.origen, usuario: datos.usuario, notas: datos.notas,
        contrasena: contrasena ? contrasena : null,
        totp: secretoTotp ? secretoTotp : ($('e-totp-quitar').checked ? '' : null)
      };
    } else {
      msg = {
        tipo: 'boveda-elemento-crear',
        titulo: datos.titulo, origen: datos.origen, usuario: datos.usuario, notas: datos.notas,
        contrasena: contrasena, totp: secretoTotp
      };
    }
    var id = editando ? actual.id : 0;
    if (pedir(msg, function () {
      avisar('Guardado.', false, true);
      if (editando) { enviar({ tipo: 'boveda-ver', id: id }); } else { mostrar('lista'); }
      pedirLista();
    })) {
      vaciar(['e-contrasena', 'e-totp', 'e-totp-quitar']);
      pintarMedidor('editar', null);
    }
  });

  // ---------- Importar ----------

  // Corta en partes sin partir un par de sustitutos (la mitad de un carácter no viaja en JSON).
  function partir(texto) {
    var partes = [];
    var i = 0;
    while (i < texto.length) {
      var fin = Math.min(i + PARTE_MAXIMA, texto.length);
      if (fin < texto.length) {
        var c = texto.charCodeAt(fin - 1);
        if (c >= 0xD800 && c <= 0xDBFF) { fin -= 1; }
      }
      partes.push(texto.slice(i, fin));
      i = fin;
    }
    return partes;
  }

  var TOPE_ARCHIVO = 16 * 1024 * 1024;

  function esCifrado(archivo) {
    return !!archivo && /\.(zip|pgp)$/i.test(archivo.name);
  }

  // Bytes de data.pgp dentro del ZIP de Proton Pass, que lo guarda sin comprimir. Solo se leen el
  // directorio y esa entrada: el ZIP puede traer además archivos adjuntos grandes.
  function pgpDeZip(archivo) {
    function leer(desde, hasta) {
      return archivo.slice(desde, hasta).arrayBuffer().then(function (b) { return new DataView(b); });
    }
    function malo(motivo) { throw new Error(motivo); }
    var base = Math.max(0, archivo.size - 65557);
    return leer(base, archivo.size).then(function (cola) {
      var i = cola.byteLength - 22;
      while (i >= 0 && cola.getUint32(i, true) !== 0x06054b50) { i -= 1; }
      if (i < 0) { malo('zip'); }
      var largo = cola.getUint32(i + 12, true);
      var inicio = cola.getUint32(i + 16, true);
      if (largo > TOPE_ARCHIVO || inicio + largo > archivo.size) { malo('zip'); }
      return leer(inicio, inicio + largo);
    }).then(function (dir) {
      var i = 0;
      var claro = false;
      while (i + 46 <= dir.byteLength && dir.getUint32(i, true) === 0x02014b50) {
        var metodo = dir.getUint16(i + 10, true);
        var cifrado = dir.getUint16(i + 8, true) & 1;
        var tam = dir.getUint32(i + 20, true);
        var real = dir.getUint32(i + 24, true);
        var largoNombre = dir.getUint16(i + 28, true);
        var sigue = i + 46 + largoNombre + dir.getUint16(i + 30, true) + dir.getUint16(i + 32, true);
        if (sigue > dir.byteLength) { malo('zip'); }
        var nombre = new TextDecoder().decode(new Uint8Array(dir.buffer, i + 46, largoNombre));
        if (nombre === 'Proton Pass/data.pgp') {
          if (metodo !== 0 || cifrado || tam !== real) { malo('zip'); }
          if (tam > TOPE_ARCHIVO) { malo('grande'); }
          var local = dir.getUint32(i + 42, true);
          return leer(local, local + 30).then(function (cab) {
            if (cab.byteLength < 30 || cab.getUint32(0, true) !== 0x04034b50) { malo('zip'); }
            var desde = local + 30 + cab.getUint16(26, true) + cab.getUint16(28, true);
            if (desde + tam > archivo.size) { malo('zip'); }
            return archivo.slice(desde, desde + tam).arrayBuffer();
          });
        }
        if (nombre === 'Proton Pass/data.json') { claro = true; }
        i = sigue;
      }
      return malo(claro ? 'claro' : 'zip');
    });
  }

  var MOTIVOS_ZIP = {
    claro: 'Ese ZIP no está cifrado. En Proton Pass, exporte otra vez con la opción PGP. No se importó nada.',
    grande: 'El archivo pesa más de 16 MB y no se puede importar.',
    zip: 'Ese ZIP no es una exportación cifrada de Proton Pass. No se importó nada.'
  };

  $('i-archivo').addEventListener('change', function () {
    $('i-frase-fila').hidden = !esCifrado($('i-archivo').files && $('i-archivo').files[0]);
    vaciar(['i-frase']);
  });

  $('f-importar').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var archivo = $('i-archivo').files && $('i-archivo').files[0];
    if (!archivo) { avisar('Elija un archivo.', true); return; }
    var esZip = /\.zip$/i.test(archivo.name);
    if (!esZip && archivo.size > TOPE_ARCHIVO) { avisar(MOTIVOS_ZIP.grande, true); return; }
    if (esCifrado(archivo) && !$('i-frase').value) { avisar('Escriba la frase con la que cifró el archivo.', true); return; }
    if (ocupado) { return; }
    var frase = esCifrado(archivo) ? tomar($('i-frase')) : '';
    ocupado = true;
    alListo = null;
    $('i-boton').disabled = true;
    avisar('Leyendo el archivo…');
    (esZip ? pgpDeZip(archivo) : archivo.arrayBuffer()).then(function (bytes) {
      var texto;
      try {
        // Estricto: un archivo en otra codificación (por ejemplo la de Windows) cambiaría en
        // silencio cada «ñ» o tilde de una contraseña. Mejor no importar nada.
        texto = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
      } catch (error) {
        bytes = null;
        frase = '';
        ocupado = false;
        $('i-boton').disabled = false;
        avisar(esCifrado(archivo) ? MOTIVOS_ZIP.zip : 'El archivo no está en UTF-8, así que no se importó nada: se cambiarían las letras con tilde o ñ de sus contraseñas. Guárdelo como «CSV UTF-8» y vuelva a intentarlo.', true);
        return;
      }
      bytes = null;
      var partes = partir(texto);
      texto = null;
      if (!partes.length) { partes = ['']; }
      avisar('Importando…');
      for (var n = 0; n < partes.length; n++) {
        var ultima = n === partes.length - 1;
        var parte = { tipo: 'boveda-importar-parte', parte: n, ultima: ultima, texto: partes[n] };
        if (ultima && frase) { parte.frase = frase; }
        enviar(parte);
      }
      partes = null;
      frase = '';
    }, function (error) {
      frase = '';
      ocupado = false;
      $('i-boton').disabled = false;
      avisar((error && MOTIVOS_ZIP[error.message]) || 'No se pudo leer el archivo.', true);
    });
  });

  function filaResumen(nombre, valor) {
    var item = el('li', 'row');
    item.appendChild(el('span', 'what', nombre));
    item.appendChild(el('span', 'num', Number(valor).toLocaleString('es-CO')));
    return item;
  }

  function pintarImportacion(d) {
    $('i-boton').disabled = false;
    vaciar(['i-archivo']);
    $('i-frase-fila').hidden = true;
    var resumen = $('i-resumen');
    resumen.textContent = '';
    var passkeys = Number(d.passkeys) || 0, dichas = 0, ajenas = false;
    resumen.appendChild(filaResumen('Contraseñas nuevas', Number(d.nuevas) - passkeys));
    (Array.isArray(d.sitios) ? d.sitios : []).forEach(function (s) {
      dichas += Number(s.cantidad) || 0;
      ajenas = ajenas || s.ajena === true;
      resumen.appendChild(filaResumen((s.ajena === true
        ? 'Llaves de acceso que no van con su acceso: ' : 'Llaves de acceso nuevas: ') + String(s.sitio), s.cantidad));
    });
    if (passkeys > dichas) { resumen.appendChild(filaResumen('Llaves de acceso nuevas de otros sitios', passkeys - dichas)); }
    resumen.appendChild(filaResumen('Repetidas (no se guardaron)', d.repetidas));
    (Array.isArray(d.omitidas) ? d.omitidas : []).forEach(function (o) {
      resumen.appendChild(filaResumen('Omitidas: ' + (MOTIVOS[o.motivo] || 'otro motivo'), o.cantidad));
    });
    $('i-resultado').hidden = false;
    avisar(ajenas
      ? 'Listo. Revise las llaves de acceso (passkeys) que no van con su acceso: son de un sitio que no está entre sus direcciones. Si no las reconoce, bórrelas. Recuerde borrar el archivo que exportó.'
      : 'Listo. La importación terminó. Recuerde borrar el archivo que exportó.', false, !ajenas);
    pedirLista();
  }

  // ---------- Exportar ----------

  $('f-exportar').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('x-maestra');
    if (!campo.value) { avisar('Escriba su clave maestra.', true); return; }
    liberarExport();
    pedir({ tipo: 'boveda-exportar', maestra: tomar(campo) });
  });

  function ofrecerDescarga(d) {
    liberarExport();
    var blob = new Blob([String(d.csv)], { type: 'text/csv' });
    enlaceExport = URL.createObjectURL(blob);
    $('x-enlace').setAttribute('href', enlaceExport);
    $('x-resultado').hidden = false;
    avisar('Exportadas ' + Number(d.filas).toLocaleString('es-CO') + ' contraseñas. El archivo queda sin protección.' +
      (d.formulas ? ' Algunas celdas empiezan con = + - o @: las de título, usuario y notas llevan un apóstrofo delante, pero una contraseña así sale tal cual. No abra el archivo en una hoja de cálculo.' : ''));
  }

  // ---------- Ajustes del gestor ----------

  function pintarAjustes() {
    var e = estadoBoveda;
    if (!e) { return; }
    var abierta = e.estado === 'abierta';
    $('a-boveda').hidden = !abierta;
    $('a-peligro').hidden = !abierta;
    // Con la bóveda abierta se vuelve con las pestañas.
    $('a-volver').hidden = abierta;
    var plazo = $('a-plazo');
    var valores = PLAZOS.slice();
    var min = Number(e.plazo_min) || 5;
    if (valores.indexOf(min) < 0) { valores.push(min); valores.sort(function (a, b) { return a - b; }); }
    plazo.textContent = '';
    valores.forEach(function (v) {
      var o = document.createElement('option');
      o.value = String(v);
      o.textContent = v + (v === 1 ? ' minuto' : ' minutos');
      plazo.appendChild(o);
    });
    plazo.value = String(min);
    var puesto = e.pin_puesto === true;
    $('a-pin-texto').textContent = puesto
      ? 'Tiene un PIN o clave corta. Abre la bóveda y muestra sus contraseñas mientras TECNO NAV siga abierto.'
      : 'Una clave corta para volver a abrir la bóveda sin escribir la clave maestra cada vez. Mínimo 6 caracteres; con letras y números protege más.';
    $('a-pin-poner').textContent = puesto ? 'Cambiar el PIN' : 'Poner un PIN';
    $('a-pin-quitar').hidden = !puesto;
    $('a-cerrar-fila').hidden = !puesto;
    $('a-plazo-texto').textContent = puesto
      ? 'Después se pide el PIN.'
      : 'Después habrá que escribir la clave maestra otra vez.';
    pintarClaves();
    $('a-ofrecer').checked = e.ofrecer !== false;
    $('a-sugerir').checked = e.sugerir !== false;
    $('a-passkeys').checked = e.passkeys !== false;
  }

  function cerrarPin() {
    $('f-pin').hidden = true;
    $('a-pin-poner').setAttribute('aria-expanded', 'false');
  }

  $('a-pin-poner').addEventListener('click', function () {
    var abrir = $('f-pin').hidden;
    cerrarPin();
    vaciar(['p-pin', 'p-pin2', 'p-maestra']);
    if (abrir) {
      $('f-pin').hidden = false;
      $('a-pin-poner').setAttribute('aria-expanded', 'true');
      $('p-pin').focus();
    }
  });
  $('p-cancelar').addEventListener('click', function () {
    cerrarPin();
    vaciar(['p-pin', 'p-pin2', 'p-maestra']);
  });
  $('f-pin').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var pin = $('p-pin').value;
    if (pin.length < PIN_MINIMO) { avisar('El PIN debe tener al menos 6 caracteres.', true); return; }
    if (pin !== $('p-pin2').value) { avisar('Los dos PIN no coinciden.', true); return; }
    if (!$('p-maestra').value) { avisar('Escriba su clave maestra.', true); return; }
    if (ocupado) { return; }
    $('p-pin2').value = '';
    pedir({ tipo: 'boveda-pin-poner', maestra: tomar($('p-maestra')), pin: tomar($('p-pin')) }, function () {
      cerrarPin();
      avisar('Listo. El PIN quedó guardado.', false, true);
      pedirEstado();
    });
    pin = null;
  });
  $('a-pin-quitar').addEventListener('click', function () {
    pedir({ tipo: 'boveda-pin-quitar' }, function () {
      cerrarPin();
      avisar('Listo. Se borró el PIN.', false, true);
      pedirEstado();
    });
  });
  $('a-cerrar').addEventListener('click', function () {
    pedir({ tipo: 'boveda-cerrar' }, function () {
      avisar('');
      pedirEstado();
    });
  });

  // Cambia una casilla de avisos: envía todas y, si falla, la deja como estaba.
  function cambiarAvisos(casilla) {
    var nuevo = casilla.checked;
    var enviado = {
      tipo: 'boveda-avisos', ofrecer: $('a-ofrecer').checked, sugerir: $('a-sugerir').checked,
      passkeys: $('a-passkeys').checked
    };
    if (!pedir(enviado, function () {
      avisar('Listo. El cambio quedó guardado.', false, true);
      pedirEstado();
    })) {
      casilla.checked = !nuevo;
    }
  }
  $('a-ofrecer').addEventListener('change', function () { cambiarAvisos($('a-ofrecer')); });
  $('a-sugerir').addEventListener('change', function () { cambiarAvisos($('a-sugerir')); });
  $('a-passkeys').addEventListener('change', function () { cambiarAvisos($('a-passkeys')); });

  $('a-plazo').addEventListener('change', function () {
    var minutos = Number($('a-plazo').value);
    pedir({ tipo: 'boveda-plazo', minutos: minutos }, function () {
      avisar('Listo. La bóveda se cerrará tras ' + minutos + (minutos === 1 ? ' minuto' : ' minutos') + ' sin usarla.', false, true);
      pedirEstado();
    });
  });

  $('f-cambiar').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var actualClave = $('c-actual').value;
    var nueva = $('c-nueva').value;
    if (!actualClave) { avisar('Escriba su clave maestra actual.', true); return; }
    if (nueva.length < MAESTRA_MINIMA) { fallaEn(CLAVES.cambiar, 'La clave nueva debe tener al menos 12 caracteres.'); return; }
    if (nueva !== $('c-nueva2').value) { fallaEn(CLAVES.cambiar2, 'Las dos claves no coinciden'); return; }
    var a = tomar($('c-actual'));
    var n = tomar($('c-nueva'));
    $('c-nueva2').value = '';
    reiniciarClaves();
    var rotar = $('c-rotar').checked;
    $('c-rotar').checked = false;
    pedir({ tipo: 'boveda-cambiar-maestra', actual: a, nueva: n, rotar: rotar }, function () {
      avisar(rotar
        ? 'Listo. Su clave maestra y la clave interna cambiaron. La hoja de recuperación anterior ya no sirve: genere una nueva. Esto protege lo que guarde o cambie desde ahora; las contraseñas que ya estaban en una copia anterior de la carpeta siguen expuestas: cámbielas en cada sitio.'
        : 'Listo. Su clave maestra cambió. Una copia anterior de la carpeta de TECNO NAV se sigue abriendo con la clave vieja. Cambiar también la clave interna protege lo que guarde o cambie desde ahora; las contraseñas que ya estaban en esa copia siguen expuestas: cámbielas en cada sitio.');
    });
  });

  $('f-hoja').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('h-maestra');
    if (!campo.value) { avisar('Escriba su clave maestra.', true); return; }
    pedir({ tipo: 'boveda-hoja', maestra: tomar(campo) });
  });

  $('m-borrar').addEventListener('click', function () { $('m-confirmar').hidden = false; });
  $('m-borrar-no').addEventListener('click', function () { $('m-confirmar').hidden = true; });
  $('m-borrar-si').addEventListener('click', function () {
    $('m-confirmar').hidden = true;
    pedir({ tipo: 'motor-borrar-contrasenas', confirmado: true }, function () {
      avisar('Listo. Se borraron las contraseñas guardadas por el motor de páginas.');
    });
  });

  $('f-destruir').addEventListener('submit', function (evento) {
    evento.preventDefault();
    var campo = $('b-maestra');
    if (!campo.value) { avisar('Escriba su clave maestra.', true); return; }
    if (!$('b-entendi').checked) { avisar('Marque la casilla para confirmar.', true); return; }
    $('b-entendi').checked = false;
    limpiarTodo();
    pedir({ tipo: 'boveda-borrar', maestra: tomar(campo) }, function () {
      avisar('La bóveda se borró. En discos de estado sólido (SSD) no se puede garantizar que no queden copias, y en un disco mecánico el espacio liberado tampoco se sobrescribe: si va a entregar el equipo, use el borrado seguro del disco.');
      pedirEstado();
    });
  });

  window.addEventListener('hashchange', function () {
    var pedida = location.hash.slice(1);
    if ((pedida === 'importar' || pedida === 'ajustes') && !$('ir-' + pedida).hidden) { $('ir-' + pedida).click(); }
  });

  if (!webview) {
    mostrar('cargando');
    avisar('Esta página solo funciona dentro de TECNO NAV.', true);
  } else {
    pedirEstado();
  }
})();
