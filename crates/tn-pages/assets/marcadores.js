// Administrador de marcadores. Pide una carpeta al navegador y la pinta con textContent (sin
// insertar HTML). Un enlace solo lleva href si la dirección es http o https. Permite crear carpetas,
// editar nombre, dirección y carpeta, mover arrastrando (a otra carpeta o a otro lugar de la
// lista) o con Subir y Bajar, borrar y buscar en todas las carpetas. Las carpetas del árbol
// también se arrastran: soltarlas en "Barra de marcadores" o en la ruta las saca de donde están.
// El clic derecho en una fila abre un menú propio con las mismas órdenes de la barra de marcadores.
(function () {
  'use strict';

  var webview = window.chrome && window.chrome.webview;
  var NS = 'http://www.w3.org/2000/svg';
  var FIN = 4294967295; // posición de más: al final de la carpeta

  var resumen = document.getElementById('resumen');
  var arbol = document.getElementById('arbol');
  var migas = document.getElementById('migas');
  var carpetaNombre = document.getElementById('carpeta-nombre');
  var carpetaCifra = document.getElementById('carpeta-cifra');
  var lista = document.getElementById('lista');
  var mensaje = document.getElementById('mensaje');
  var panel = document.getElementById('confirmar');
  var textoPanel = document.getElementById('confirmar-texto');
  var nombre = document.getElementById('nombre-carpeta');
  var formCarpeta = document.getElementById('nueva-carpeta');
  var botonCarpeta = document.getElementById('carpeta-nueva');
  var buscar = document.getElementById('buscar-texto');
  var limpiar = document.getElementById('buscar-limpiar');
  var columnaSitio = document.getElementById('columna-sitio');
  var cabeceraTabla = document.getElementById('cabecera-tabla');
  var borrarCarpeta = document.getElementById('borrar-carpeta');

  var carpetaActual = null;
  var carpetas = [];      // todas las carpetas en orden de árbol: { id, titulo, nivel, cantidad }
  var ultimo = null;      // última carpeta recibida, para repintar sin pedir
  var buscando = '';      // texto de la búsqueda en curso ('' = se muestra la carpeta)
  var porBorrar = null;
  var editando = null;    // id que se está editando
  var menu = null;        // menú del clic derecho abierto: { nodo, volver }
  var arrastrado = null;  // lo que se arrastra: { id, indice } (indice -1 si no está en la lista)

  // Íconos de línea (Lucide), dibujados con nodos SVG.
  var ICONOS = {
    carpeta: [['path', { d: 'M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z' }]],
    enlace: [['circle', { cx: 12, cy: 12, r: 10 }], ['path', { d: 'M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20' }], ['path', { d: 'M2 12h20' }]],
    barra: [['rect', { x: 3, y: 4, width: 18, height: 16, rx: 2 }], ['path', { d: 'M3 9h18' }]],
    subir: [['path', { d: 'm5 12 7-7 7 7' }], ['path', { d: 'M12 19V5' }]],
    bajar: [['path', { d: 'M12 5v14' }], ['path', { d: 'm19 12-7 7-7-7' }]],
    editar: [['path', { d: 'M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z' }], ['path', { d: 'm15 5 4 4' }]],
    borrar: [['path', { d: 'M3 6h18' }], ['path', { d: 'M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6' }], ['path', { d: 'M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2' }], ['path', { d: 'M10 11v6' }], ['path', { d: 'M14 11v6' }]],
    asa: [['circle', { cx: 9, cy: 6, r: 1 }], ['circle', { cx: 9, cy: 12, r: 1 }], ['circle', { cx: 9, cy: 18, r: 1 }], ['circle', { cx: 15, cy: 6, r: 1 }], ['circle', { cx: 15, cy: 12, r: 1 }], ['circle', { cx: 15, cy: 18, r: 1 }]]
  };

  function icono(nombreIcono) {
    var svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('class', 'ico');
    svg.setAttribute('aria-hidden', 'true');
    ICONOS[nombreIcono].forEach(function (parte) {
      var nodo = document.createElementNS(NS, parte[0]);
      Object.keys(parte[1]).forEach(function (k) { nodo.setAttribute(k, String(parte[1][k])); });
      svg.appendChild(nodo);
    });
    return svg;
  }

  function enviar(objeto) {
    if (webview) { webview.postMessage(objeto); }
  }

  function pedir(carpeta) {
    carpetaActual = carpeta;
    editando = null;
    enviar({ tipo: 'marcadores-pedir', carpeta: carpeta });
  }

  function recargar() {
    if (buscando) {
      enviar({ tipo: 'marcadores-buscar', texto: buscando });
    }
    // La carpeta se pide siempre: el árbol y las cifras deben quedar al día.
    enviar({ tipo: 'marcadores-pedir', carpeta: carpetaActual });
  }

  function mover(id, padre, posicion) {
    enviar({ tipo: 'marcador-mover', id: id, padre: padre, posicion: posicion });
  }

  function el(nombreNodo, clase, texto) {
    var nodo = document.createElement(nombreNodo);
    if (clase) { nodo.className = clase; }
    if (texto !== undefined) { nodo.textContent = texto; }
    return nodo;
  }

  function botonIcono(nombreIcono, etiqueta, alPulsar, clase) {
    var b = el('button', 'icon-btn' + (clase ? ' ' + clase : ''));
    b.type = 'button';
    b.title = etiqueta;
    b.setAttribute('aria-label', etiqueta);
    b.appendChild(icono(nombreIcono));
    b.addEventListener('click', alPulsar);
    return b;
  }

  function dos(n) { return n < 10 ? '0' + n : String(n); }

  function esWeb(direccion) {
    return /^https?:\/\//i.test(direccion || '');
  }

  function sitio(direccion) {
    try { return new URL(direccion).host; } catch (e) { return ''; }
  }

  function nombreCarpeta(id) {
    if (id === null || id === undefined) { return 'Barra de marcadores'; }
    for (var i = 0; i < carpetas.length; i++) {
      if (carpetas[i].id === id) { return carpetas[i].titulo; }
    }
    return 'Barra de marcadores';
  }

  // `destino` es la carpeta `id` o una que está dentro de ella: ahí no se puede mover `id`.
  function dentroDe(destino, id) {
    if (destino === null || destino === undefined) { return false; }
    var nivel = -1;
    for (var i = 0; i < carpetas.length; i++) {
      var c = carpetas[i];
      if (nivel >= 0) {
        if (c.nivel <= nivel) { return false; }
        if (c.id === destino) { return true; }
      } else if (c.id === id) {
        if (destino === id) { return true; }
        nivel = c.nivel;
      }
    }
    return false;
  }

  // Lugar de `id` en la carpeta abierta, o -1 si no está en ella.
  function indiceEnLista(id) {
    var items = (ultimo && ultimo.items) || [];
    for (var i = 0; i < items.length; i++) {
      if (items[i].id === id) { return i; }
    }
    return -1;
  }

  // Carpeta que contiene a la abierta (null si la abierta está en la barra).
  function carpetaPadre() {
    var ruta = (ultimo && ultimo.ruta) || [];
    return ruta.length >= 2 ? ruta[ruta.length - 2].id : null;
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

  // Cabecera: el título es el dato.
  function pintarResumen(enlaces, totalCarpetas) {
    resumen.textContent = '';
    resumen.appendChild(el('span', 'mk-num', String(enlaces)));
    resumen.appendChild(document.createTextNode(' '));
    var palabra = el('em', '', enlaces === 1 ? 'marcador' : 'marcadores');
    resumen.appendChild(palabra);
    resumen.appendChild(document.createTextNode(' en '));
    resumen.appendChild(el('span', 'mk-num', String(totalCarpetas)));
    resumen.appendChild(document.createTextNode(totalCarpetas === 1 ? ' carpeta' : ' carpetas'));
  }

  // Árbol de carpetas de la izquierda y ruta de la carpeta abierta. Cada carpeta recibe lo que
  // se suelta encima, salvo una carpeta soltada en sí misma o en una de las suyas.
  function destinoDeArrastre(nodo, padre) {
    function admite() { return arrastrado && !dentroDe(padre, arrastrado.id); }
    nodo.addEventListener('dragover', function (e) {
      if (!admite()) { return; }
      e.preventDefault();
      nodo.classList.add('is-drop');
    });
    nodo.addEventListener('dragleave', function () { nodo.classList.remove('is-drop'); });
    nodo.addEventListener('drop', function (e) {
      e.preventDefault();
      nodo.classList.remove('is-drop');
      if (!admite()) { return; }
      mover(arrastrado.id, padre, FIN);
      avisar('Movido a ' + nombreCarpeta(padre) + '.', false);
      arrastrado = null;
    });
  }

  // Una carpeta del árbol se arrastra como una fila de la lista.
  function origenDeArrastre(nodo, id) {
    nodo.draggable = true;
    nodo.addEventListener('dragstart', function (e) {
      arrastrado = { id: id, indice: indiceEnLista(id) };
      e.dataTransfer.effectAllowed = 'move';
      e.dataTransfer.setData('text/plain', String(id));
      nodo.classList.add('is-dragging');
    });
    nodo.addEventListener('dragend', function () {
      nodo.classList.remove('is-dragging');
      arrastrado = null;
    });
  }

  function itemArbol(id, titulo, nivel, cantidad, esRaiz) {
    var li = el('li');
    var b = el('button', 'mk-tree-item' + (id === carpetaActual && !buscando ? ' is-active' : ''));
    b.type = 'button';
    if (nivel > 1) { b.style.paddingLeft = (12 + (nivel - 1) * 16) + 'px'; }
    b.appendChild(icono(esRaiz ? 'barra' : 'carpeta'));
    b.appendChild(el('span', 'mk-tree-name', titulo));
    b.appendChild(el('span', 'mk-tree-count', String(cantidad)));
    if (id === carpetaActual && !buscando) { b.setAttribute('aria-current', 'true'); }
    b.addEventListener('click', function () { salirDeBusqueda(); pedir(id); });
    destinoDeArrastre(b, id);
    if (!esRaiz) { origenDeArrastre(b, id); }
    li.appendChild(b);
    return li;
  }

  function pintarArbol(raiz) {
    arbol.textContent = '';
    arbol.appendChild(itemArbol(null, 'Barra de marcadores', 1, raiz, true));
    carpetas.forEach(function (c) {
      arbol.appendChild(itemArbol(c.id, c.titulo, c.nivel + 1, c.cantidad, false));
    });
  }

  function pintarMigas(ruta) {
    migas.textContent = '';
    if (!ruta.length) { return; }
    var raiz = el('button', 'mk-crumb', 'Barra de marcadores');
    raiz.type = 'button';
    raiz.addEventListener('click', function () { pedir(null); });
    destinoDeArrastre(raiz, null);
    migas.appendChild(raiz);
    ruta.slice(0, -1).forEach(function (paso) {
      migas.appendChild(el('span', 'mk-sep', '/'));
      var b = el('button', 'mk-crumb', paso.titulo);
      b.type = 'button';
      b.addEventListener('click', function () { pedir(paso.id); });
      destinoDeArrastre(b, paso.id);
      migas.appendChild(b);
    });
  }

  // Selector de carpeta del formulario de edición. Una carpeta no se ofrece como destino de
  // sí misma ni de lo que contiene.
  function selectorCarpeta(item) {
    var sel = el('select', 'mk-field');
    sel.setAttribute('aria-label', 'Carpeta');
    var raiz = el('option', '', 'Barra de marcadores');
    raiz.value = 'raiz';
    sel.appendChild(raiz);
    var saltarHasta = -1;
    carpetas.forEach(function (c) {
      if (saltarHasta >= 0) {
        if (c.nivel > saltarHasta) { return; }
        saltarHasta = -1;
      }
      if (item.carpeta && c.id === item.id) { saltarHasta = c.nivel; return; }
      var o = el('option', '', '   '.repeat(c.nivel) + c.titulo);
      o.value = String(c.id);
      sel.appendChild(o);
    });
    sel.value = carpetaActual === null ? 'raiz' : String(carpetaActual);
    return sel;
  }

  function etiquetado(texto, control) {
    var l = el('label', 'mk-edit-field');
    l.appendChild(el('span', 'eyebrow', texto));
    l.appendChild(control);
    return l;
  }

  function campo(valor, maximo) {
    var c = el('input', 'mk-field');
    c.type = 'text';
    c.value = valor || '';
    c.maxLength = maximo;
    c.autocomplete = 'off';
    return c;
  }

  // Edición en la fila: nombre, dirección (en un enlace) y carpeta.
  function formularioEdicion(item) {
    var form = el('form', 'mk-edit');
    form.noValidate = true;
    var titulo = campo(item.titulo, 1024);
    form.appendChild(etiquetado('Nombre', titulo));
    var direccion = null;
    if (!item.carpeta) {
      direccion = campo(item.url, 8192);
      form.appendChild(etiquetado('Dirección', direccion));
    }
    var sel = selectorCarpeta(item);
    form.appendChild(etiquetado('Carpeta', sel));
    var acciones = el('p', 'mk-edit-actions');
    var guardar = el('button', 'btn-primary mk-btn-sm', 'Guardar');
    guardar.type = 'submit';
    var cancelar = el('button', 'mk-link', 'Cancelar');
    cancelar.type = 'button';
    acciones.appendChild(guardar);
    acciones.appendChild(cancelar);
    form.appendChild(acciones);

    form.addEventListener('submit', function (e) {
      e.preventDefault();
      var t = titulo.value.trim();
      if (!t) { titulo.focus(); return; }
      var u = direccion ? direccion.value.trim() : '';
      if (direccion && !u) { direccion.focus(); return; }
      var destino = sel.value === 'raiz' ? null : Number(sel.value);
      editando = null;
      var cambio = false;
      if (direccion && (t !== item.titulo || u !== item.url)) {
        enviar({ tipo: 'marcador-editar', id: item.id, titulo: t, url: u });
        cambio = true;
      } else if (!direccion && t !== item.titulo) {
        enviar({ tipo: 'marcador-renombrar', id: item.id, titulo: t });
        cambio = true;
      }
      if (destino !== carpetaActual) {
        mover(item.id, destino, FIN);
        avisar('Movido a ' + nombreCarpeta(destino) + '.', false);
        cambio = true;
      }
      if (!cambio) { repintar(); }
    });
    cancelar.addEventListener('click', function () { editando = null; repintar(); });
    form.addEventListener('keydown', function (e) {
      if (e.key === 'Escape') { e.preventDefault(); editando = null; repintar(); }
    });
    return form;
  }

  function celdaNombre(item) {
    var celda = el('span', 'mk-c-name');
    celda.appendChild(icono(item.carpeta ? 'carpeta' : 'enlace'));
    if (item.carpeta) {
      var abrir = el('button', 'mk-name mk-folder', item.titulo);
      abrir.type = 'button';
      abrir.addEventListener('click', function () { pedir(item.id); });
      celda.appendChild(abrir);
    } else if (esWeb(item.url)) {
      var enlace = el('a', 'mk-name', item.titulo || item.url);
      enlace.href = item.url;
      celda.appendChild(enlace);
    } else {
      celda.appendChild(el('span', 'mk-name', item.titulo));
    }
    return celda;
  }

  // Menú del clic derecho (role="menu"). Cada orden es un botón; las flechas lo recorren, Escape y
  // el clic fuera lo cierran. La posición se fija con propiedades de estilo desde el script.
  function cerrarMenu(devolverFoco) {
    if (!menu) { return; }
    var actual = menu;
    menu = null;
    if (actual.nodo.parentNode) { actual.nodo.parentNode.removeChild(actual.nodo); }
    if (devolverFoco && actual.volver && document.body.contains(actual.volver)) { actual.volver.focus(); }
  }

  function abrirMenu(e, ordenes) {
    cerrarMenu(false);
    var nodo = el('div', 'mk-menu');
    nodo.setAttribute('role', 'menu');
    nodo.setAttribute('aria-label', 'Acciones del marcador');
    var botones = [];
    ordenes.forEach(function (orden) {
      var b = el('button', 'mk-menu-item' + (orden.peligro ? ' is-danger' : ''), orden.texto);
      b.type = 'button';
      b.setAttribute('role', 'menuitem');
      b.tabIndex = -1;
      b.addEventListener('click', function () {
        cerrarMenu(false);
        orden.hacer();
      });
      nodo.appendChild(b);
      botones.push(b);
    });
    nodo.addEventListener('keydown', function (ev) {
      var i = botones.indexOf(document.activeElement);
      if (ev.key === 'ArrowDown') { ev.preventDefault(); botones[(i + 1) % botones.length].focus(); }
      else if (ev.key === 'ArrowUp') { ev.preventDefault(); botones[(i + botones.length - 1) % botones.length].focus(); }
      else if (ev.key === 'Home') { ev.preventDefault(); botones[0].focus(); }
      else if (ev.key === 'End') { ev.preventDefault(); botones[botones.length - 1].focus(); }
      else if (ev.key === 'Escape') { ev.preventDefault(); cerrarMenu(true); }
      else if (ev.key === 'Tab') { ev.preventDefault(); cerrarMenu(true); }
    });
    menu = { nodo: nodo, volver: document.activeElement };
    document.body.appendChild(nodo);
    // Dentro de la ventana: se mide y se corre si no cabe.
    var x = e.clientX;
    var y = e.clientY;
    if (!x && !y && e.target && e.target.getBoundingClientRect) {
      var r = e.target.getBoundingClientRect();
      x = r.left + 16;
      y = r.bottom;
    }
    var ancho = nodo.offsetWidth;
    var alto = nodo.offsetHeight;
    nodo.style.left = Math.max(8, Math.min(x, window.innerWidth - ancho - 8)) + 'px';
    nodo.style.top = Math.max(8, Math.min(y, window.innerHeight - alto - 8)) + 'px';
    botones[0].focus();
  }

  document.addEventListener('mousedown', function (e) {
    if (menu && !menu.nodo.contains(e.target)) { cerrarMenu(false); }
  });
  document.addEventListener('keydown', function (e) {
    if (menu && e.key === 'Escape' && !menu.nodo.contains(document.activeElement)) { cerrarMenu(true); }
  });
  window.addEventListener('blur', function () { cerrarMenu(false); });
  window.addEventListener('resize', function () { cerrarMenu(false); });
  window.addEventListener('scroll', function () { cerrarMenu(false); }, true);

  // Un clic derecho sobre una fila abre el menú propio; fuera de las filas queda el del motor.
  // `abrir` es el elemento que ya abre el marcador al pulsarlo (el enlace o el botón de carpeta).
  function menuDeFila(fila, item, abrir, puedeEditar) {
    fila.addEventListener('contextmenu', function (e) {
      if (editando === item.id) { return; }
      e.preventDefault();
      var ordenes = [];
      if (abrir) { ordenes.push({ texto: 'Abrir', hacer: function () { abrir.click(); } }); }
      if (!item.carpeta) {
        ordenes.push({
          texto: 'Abrir en otra pestaña sin salir de esta',
          hacer: function () { enviar({ tipo: 'marcador-abrir-fondo', id: item.id }); }
        });
      }
      if (puedeEditar) {
        ordenes.push({ texto: 'Editar…', hacer: function () { editando = item.id; repintar(); } });
      }
      ordenes.push({ texto: 'Borrar', peligro: true, hacer: function () { pedirBorrar(item); } });
      abrirMenu(e, ordenes);
    });
  }

  function pedirBorrar(item) {
    porBorrar = item;
    textoPanel.textContent = item.carpeta
      ? 'Se borrará la carpeta "' + item.titulo + '" con todo lo que contiene.'
      : 'Se borrará el marcador "' + item.titulo + '".';
    document.getElementById('confirmar-titulo').textContent = item.carpeta ? 'Borrar carpeta' : 'Borrar marcador';
    panel.hidden = false;
    document.getElementById('confirmar-no').focus();
  }

  // Arrastrar dentro de la lista: la mitad de arriba deja el marcador antes de la fila, la de
  // abajo después; el centro de una carpeta lo mete en ella.
  function zona(fila, item, e) {
    var r = fila.getBoundingClientRect();
    var y = (e.clientY - r.top) / Math.max(1, r.height);
    if (item.carpeta && y > 0.3 && y < 0.7) { return 'dentro'; }
    return y < 0.5 ? 'antes' : 'despues';
  }

  function arrastrable(fila, item, i) {
    fila.draggable = true;
    fila.addEventListener('dragstart', function (e) {
      arrastrado = { id: item.id, indice: i };
      e.dataTransfer.effectAllowed = 'move';
      e.dataTransfer.setData('text/plain', String(item.id));
      fila.classList.add('is-dragging');
    });
    fila.addEventListener('dragend', function () {
      fila.classList.remove('is-dragging');
      arrastrado = null;
      Array.prototype.forEach.call(lista.children, function (f) {
        f.classList.remove('drop-antes', 'drop-despues', 'drop-dentro');
      });
    });
    // Una carpeta no cae dentro de sí misma: ni en una de sus filas ni en la lista de una
    // carpeta suya.
    function zonaValida(e) {
      if (!arrastrado || arrastrado.id === item.id) { return null; }
      var z = zona(fila, item, e);
      if (z === 'dentro' ? dentroDe(item.id, arrastrado.id) : dentroDe(carpetaActual, arrastrado.id)) {
        return null;
      }
      return z;
    }
    fila.addEventListener('dragover', function (e) {
      var z = zonaValida(e);
      if (!z) { return; }
      e.preventDefault();
      fila.classList.toggle('drop-antes', z === 'antes');
      fila.classList.toggle('drop-despues', z === 'despues');
      fila.classList.toggle('drop-dentro', z === 'dentro');
    });
    fila.addEventListener('dragleave', function () {
      fila.classList.remove('drop-antes', 'drop-despues', 'drop-dentro');
    });
    fila.addEventListener('drop', function (e) {
      e.preventDefault();
      var z = zonaValida(e);
      fila.classList.remove('drop-antes', 'drop-despues', 'drop-dentro');
      if (!z) { return; }
      if (z === 'dentro') {
        mover(arrastrado.id, item.id, FIN);
        avisar('Movido a ' + item.titulo + '.', false);
      } else {
        // La posición se cuenta sin el arrastrado, como en la barra. Lo que viene de otra
        // carpeta (desde el árbol) entra en ese lugar.
        var destino = z === 'antes' ? i : i + 1;
        if (arrastrado.indice < 0) {
          mover(arrastrado.id, carpetaActual, destino);
          avisar('Movido a ' + nombreCarpeta(carpetaActual) + '.', false);
        } else {
          if (arrastrado.indice < destino) { destino -= 1; }
          if (destino !== arrastrado.indice) { mover(arrastrado.id, carpetaActual, destino); }
        }
      }
      arrastrado = null;
    });
  }

  function vacio(texto) {
    var li = el('li', 'mk-empty');
    li.appendChild(el('p', 'eyebrow', buscando ? 'Búsqueda' : nombreCarpeta(carpetaActual)));
    li.appendChild(el('p', 'mk-empty-text', texto));
    return li;
  }

  function pintar(datos) {
    cerrarMenu(false);
    pintarMigas(datos.ruta || []);
    carpetaNombre.textContent = nombreCarpeta(carpetaActual);
    borrarCarpeta.hidden = carpetaActual === null;
    var items = (datos.items || []).slice();
    carpetaCifra.textContent = dos(items.length) + (items.length === 1 ? ' elemento' : ' elementos');
    lista.textContent = '';
    cabeceraTabla.hidden = !items.length;
    if (!items.length) {
      lista.appendChild(vacio(datos.carpeta === null
        ? 'Aún no tiene marcadores. Pulse la estrella de la barra de direcciones o Ctrl+D para guardar la página abierta.'
        : 'Esta carpeta está vacía. Arrastre aquí un marcador desde otra carpeta o guarde la página abierta con Ctrl+D.'));
      return;
    }
    items.forEach(function (item, i) {
      var fila = el('li', 'mk-row');
      fila.setAttribute('role', 'row');
      if (editando === item.id) {
        fila.classList.add('is-editing');
        fila.appendChild(formularioEdicion(item));
        lista.appendChild(fila);
        return;
      }
      var n = el('span', 'mk-c-n');
      n.appendChild(icono('asa'));
      fila.appendChild(n);
      var celda = celdaNombre(item);
      fila.appendChild(celda);
      fila.appendChild(el('span', 'mk-c-host', item.carpeta ? '' : sitio(item.url)));
      var acciones = el('span', 'mk-c-act');
      var subir = botonIcono('subir', 'Subir ' + item.titulo, function () {
        mover(item.id, carpetaActual, i - 1);
      }, 'mk-mover');
      subir.disabled = i === 0;
      acciones.appendChild(subir);
      var bajar = botonIcono('bajar', 'Bajar ' + item.titulo, function () {
        mover(item.id, carpetaActual, i + 1);
      }, 'mk-mover');
      bajar.disabled = i === items.length - 1;
      acciones.appendChild(bajar);
      acciones.appendChild(botonIcono('editar', 'Editar ' + item.titulo, function () {
        editando = item.id;
        repintar();
      }));
      acciones.appendChild(botonIcono('borrar', 'Borrar ' + item.titulo, function () {
        pedirBorrar(item);
      }, 'is-danger'));
      fila.appendChild(acciones);
      arrastrable(fila, item, i);
      menuDeFila(fila, item, celda.querySelector('a.mk-name, button.mk-name'), true);
      lista.appendChild(fila);
    });
    var activo = lista.querySelector('.mk-edit input');
    if (activo) { activo.focus(); activo.select(); }
  }

  function pintarBusqueda(datos) {
    cerrarMenu(false);
    migas.textContent = '';
    carpetaNombre.textContent = 'Resultados para "' + datos.texto + '"';
    var items = datos.items || [];
    carpetaCifra.textContent = dos(items.length) + (items.length === 1 ? ' coincidencia' : ' coincidencias');
    lista.textContent = '';
    cabeceraTabla.hidden = !items.length;
    if (!items.length) {
      lista.appendChild(vacio('Ningún marcador coincide con lo buscado. Pruebe con otra palabra o con parte de la dirección.'));
      return;
    }
    items.forEach(function (item) {
      var fila = el('li', 'mk-row');
      fila.setAttribute('role', 'row');
      fila.appendChild(el('span', 'mk-c-n'));
      var celdaBusqueda = celdaNombre({ titulo: item.titulo, url: item.url, carpeta: false });
      fila.appendChild(celdaBusqueda);
      var lugar = el('span', 'mk-c-host');
      var ir = el('button', 'mk-link', nombreCarpeta(item.carpeta));
      ir.type = 'button';
      ir.title = 'Abrir la carpeta donde está';
      ir.addEventListener('click', function () {
        salirDeBusqueda();
        pedir(item.carpeta === undefined ? null : item.carpeta);
      });
      lugar.appendChild(ir);
      fila.appendChild(lugar);
      var acciones = el('span', 'mk-c-act');
      acciones.appendChild(botonIcono('borrar', 'Borrar ' + item.titulo, function () {
        pedirBorrar({ id: item.id, titulo: item.titulo, carpeta: false });
      }, 'is-danger'));
      fila.appendChild(acciones);
      menuDeFila(fila, { id: item.id, titulo: item.titulo, carpeta: false }, celdaBusqueda.querySelector('a.mk-name'), false);
      lista.appendChild(fila);
    });
  }

  function repintar() {
    if (ultimo) { pintar(ultimo); }
  }

  // Modo búsqueda: la columna dice dónde está cada resultado y no se crean carpetas.
  function modoBusqueda(activo) {
    document.body.classList.toggle('mk-searching', activo);
    limpiar.hidden = !activo;
    columnaSitio.textContent = activo ? 'Carpeta' : 'Sitio';
  }

  function salirDeBusqueda() {
    buscando = '';
    buscar.value = '';
    modoBusqueda(false);
  }

  function alResponder(evento) {
    var datos = evento.data;
    if (!datos || typeof datos !== 'object') { return; }
    if (datos.tipo === 'marcadores') {
      carpetaActual = datos.carpeta === undefined ? null : datos.carpeta;
      carpetas = datos.carpetas || [];
      ultimo = datos;
      pintarResumen(datos.enlaces || 0, carpetas.length);
      pintarArbol(datos.raiz || 0);
      if (!buscando) { pintar(datos); }
    } else if (datos.tipo === 'marcadores-encontrados') {
      if (buscando && datos.texto === buscando) { pintarBusqueda(datos); }
    } else if (datos.tipo === 'listo') {
      recargar();
    } else if (datos.tipo === 'error') {
      avisar(String(datos.mensaje || 'No se pudo completar la acción.'), true);
      recargar();
    }
  }

  if (webview) { webview.addEventListener('message', alResponder); }

  // «Carpeta nueva»: el campo del nombre aparece al pulsar el botón. Enter crea, Escape cancela.
  function cerrarCarpeta() {
    formCarpeta.hidden = true;
    botonCarpeta.setAttribute('aria-expanded', 'false');
    nombre.value = '';
    botonCarpeta.focus();
  }
  botonCarpeta.addEventListener('click', function () {
    if (!formCarpeta.hidden) { cerrarCarpeta(); return; }
    formCarpeta.hidden = false;
    botonCarpeta.setAttribute('aria-expanded', 'true');
    nombre.focus();
  });
  document.getElementById('cancelar-carpeta').addEventListener('click', cerrarCarpeta);
  formCarpeta.addEventListener('keydown', function (e) {
    if (e.key === 'Escape') { e.preventDefault(); cerrarCarpeta(); }
  });
  formCarpeta.addEventListener('submit', function (e) {
    e.preventDefault();
    var titulo = nombre.value.trim();
    if (!titulo) { nombre.focus(); return; }
    salirDeBusqueda();
    enviar({ tipo: 'carpeta-crear', padre: carpetaActual, titulo: titulo });
    avisar('Carpeta "' + titulo + '" creada.', false);
    cerrarCarpeta();
  });

  document.getElementById('buscar').addEventListener('submit', function (e) {
    e.preventDefault();
    var texto = buscar.value.trim();
    if (!texto) { salirDeBusqueda(); repintar(); pintarArbol(ultimo ? ultimo.raiz || 0 : 0); return; }
    buscando = texto;
    modoBusqueda(true);
    avisar('', false);
    enviar({ tipo: 'marcadores-buscar', texto: texto });
  });
  limpiar.addEventListener('click', function () {
    salirDeBusqueda();
    repintar();
    if (ultimo) { pintarArbol(ultimo.raiz || 0); }
    buscar.focus();
  });

  // Borrar la carpeta abierta: al confirmar se vuelve a la que la contiene.
  borrarCarpeta.addEventListener('click', function () {
    if (carpetaActual === null) { return; }
    pedirBorrar({ id: carpetaActual, titulo: nombreCarpeta(carpetaActual), carpeta: true });
  });

  document.getElementById('confirmar-si').addEventListener('click', function () {
    if (porBorrar) {
      if (porBorrar.id === carpetaActual) {
        carpetaActual = carpetaPadre();
        editando = null;
      }
      enviar({ tipo: 'marcador-borrar', id: porBorrar.id });
      avisar(porBorrar.carpeta ? 'Carpeta "' + porBorrar.titulo + '" borrada.' : 'Marcador "' + porBorrar.titulo + '" borrado.', false);
    }
    porBorrar = null;
    panel.hidden = true;
  });
  document.getElementById('confirmar-no').addEventListener('click', function () {
    porBorrar = null;
    panel.hidden = true;
  });

  if (!webview) {
    avisar('Esta página solo funciona dentro de TECNO NAV.', true);
  }
  pedir(null);
})();
