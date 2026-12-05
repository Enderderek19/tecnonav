// Lo que el oscurecido del motor no alcanza: páginas que dicen traer modo nocturno y no lo traen,
// páginas que piden «solo claro» y fondos con imagen. Y lo que hace de más: a una página que ya es
// oscura sin declararlo (WhatsApp con su tema oscuro) la oscurecía otra vez e invertía sus fotos e
// íconos claros; a esa se la declara oscura y el motor la deja como está. Se corre al cargar cada documento principal
// con el modo puesto, y otra vez 1,5 s después (páginas que se arman solas). Con `false` deja todo
// como estaba. Sin sondeos ni observadores: lo que aparezca más tarde queda como lo pinte su página.
(function (on) {
  'use strict';
  try {
    var d = document, key = Symbol.for('tn-noche'), state = d[key];
    if (!on) {
      if (state) { state.off(); }
      return;
    }
    if (!state) {
      state = start();
      Object.defineProperty(d, key, { value: state, configurable: true });
    }
    state.pass();
    state.again();
  } catch (e) { /* la página queda como la pinte el motor */ }

  function start() {
    var sheet = new CSSStyleSheet(), alive = true, forced = false, marks = 0, timer = 0;
    var own = false, darkPasses = 0;
    var done = new Map(), colors = new Map(), ctx = null;
    var DIM = 'linear-gradient(rgba(0,0,0,.68),rgba(0,0,0,.68)),';

    // Color calculado, en cualquier notación, como [rojo, verde, azul, opacidad].
    function rgba(text) {
      var found = colors.get(text);
      if (found) { return found; }
      if (!ctx) {
        var canvas = d.createElement('canvas');
        canvas.width = canvas.height = 1;
        ctx = canvas.getContext('2d', { willReadFrequently: true });
      }
      ctx.clearRect(0, 0, 1, 1);
      ctx.fillStyle = 'transparent';
      ctx.fillStyle = text;
      ctx.fillRect(0, 0, 1, 1);
      var p = ctx.getImageData(0, 0, 1, 1).data;
      found = [p[0], p[1], p[2], p[3] / 255];
      colors.set(text, found);
      return found;
    }
    function solid(e) {
      var c = rgba(getComputedStyle(e).backgroundColor);
      return c[3] >= 0.5 ? c : null;
    }
    function isLight(c) { return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] > 128; }
    function hasUrl(style) { return style.backgroundImage.indexOf('url(') >= 0; }

    // ¿La página le dijo al motor que no la oscurezca?
    function scheme(root) {
      var own = getComputedStyle(root).colorScheme;
      if (own === 'normal') {
        var meta = d.querySelector('meta[name="color-scheme" i]');
        own = meta ? String(meta.content) : '';
      }
      return own;
    }

    // Cuántos puntos se ven claros y cuántos cuentan. Vale el primer fondo opaco de cada punto; si
    // no hay, el del documento. Los que caen sobre una imagen de fondo no cuentan.
    function tally(stacks, root, body, dark) {
      var base = solid(root) || solid(body), light = 0, seen = 0;
      stacks.forEach(function (stack) {
        for (var i = 0; i < stack.length; i++) {
          if (hasUrl(getComputedStyle(stack[i]))) { return; }
          var c = solid(stack[i]);
          if (c) {
            seen++;
            if (isLight(c)) { light++; }
            return;
          }
        }
        seen++;
        if (base ? isLight(base) : !dark) { light++; }
      });
      return { light: light, seen: seen };
    }

    function area(e, W, H) {
      var r = e.getBoundingClientRect();
      var w = Math.min(r.right, W) - Math.max(r.left, 0), h = Math.min(r.bottom, H) - Math.max(r.top, 0);
      return w > 0 && h > 0 ? w * h / (W * H) : 0;
    }
    function mark(e, pseudo, props) {
      var did = done.get(e) || {};
      if (did[pseudo || 'self'] || marks > 60) { return; }
      did[pseudo || 'self'] = true;
      done.set(e, did);
      var n = e.getAttribute('data-tn-noche');
      if (!n) {
        n = String(++marks);
        e.setAttribute('data-tn-noche', n);
      }
      var at = sheet.insertRule('[data-tn-noche="' + n + '"]' + pseudo + '{}', sheet.cssRules.length);
      Object.keys(props).forEach(function (name) {
        sheet.cssRules[at].style.setProperty(name, props[name], 'important');
      });
    }

    // Una imagen grande con algo opaco encima hace de fondo. La que está a la vista es contenido.
    function isBackdrop(img, stacks) {
      return stacks.some(function (stack) {
        var at = stack.indexOf(img);
        return at > 0 && stack.slice(0, at).some(function (e) { return !e.contains(img) && solid(e); });
      });
    }
    function dim(e, stacks, W, H, whole) {
      if (e.tagName === 'IMG') {
        if (area(e, W, H) >= 0.3 && isBackdrop(e, stacks)) { mark(e, '', { filter: 'brightness(.4)' }); }
        return;
      }
      ['', '::before', '::after'].forEach(function (pseudo) {
        var c = getComputedStyle(e, pseudo || null);
        if (!hasUrl(c) || (pseudo && (c.content === 'none' || c.content === 'normal'))) { return; }
        var part = pseudo ? (parseFloat(c.width) || 0) * (parseFloat(c.height) || 0) / (W * H)
          : whole ? 1 : area(e, W, H);
        if (part < 0.25) { return; }
        // Un dibujo chico y suelto (un logo puesto de fondo) no es el fondo.
        var size = parseFloat(c.backgroundSize);
        if (/px/.test(c.backgroundSize) && size < W / 3 && /no-repeat/.test(c.backgroundRepeat)) { return; }
        mark(e, pseudo, {
          'background-image': DIM + c.backgroundImage,
          'background-size': 'auto,' + c.backgroundSize,
          'background-position': '0 0,' + c.backgroundPosition,
          'background-repeat': 'repeat,' + c.backgroundRepeat,
          'background-attachment': 'scroll,' + c.backgroundAttachment,
          'background-origin': 'border-box,' + c.backgroundOrigin,
          'background-clip': 'border-box,' + c.backgroundClip
        });
      });
    }

    function pass() {
      var root = d.documentElement, body = d.body, W = innerWidth, H = innerHeight;
      if (!alive || !root || !body || W < 50 || H < 50) { return; }
      if (d.adoptedStyleSheets.indexOf(sheet) < 0) {
        d.adoptedStyleSheets = Array.from(d.adoptedStyleSheets).concat(sheet);
      }
      var parts = [0.06, 0.28, 0.5, 0.72, 0.94], stacks = [], all = new Set([root, body]);
      parts.forEach(function (y) {
        parts.forEach(function (x) {
          var stack = d.elementsFromPoint(x * W, y * H);
          stacks.push(stack);
          stack.forEach(function (e) { if (all.size < 200) { all.add(e); } });
        });
      });
      var says = scheme(root), dark = /dark/.test(says), t = tally(stacks, root, body, dark);
      if (!forced && !own && (dark || /only/.test(says)) && t.seen > 0 && t.light * 2 > t.seen) {
        forced = true;
        sheet.insertRule('*,*::before,*::after{color-scheme:light!important}', 0);
      }
      // Oscura por sus propios colores: más de la mitad de los puntos sobre un fondo opaco oscuro.
      // Si además no lo declara, se le declara, pero solo si se ve así en las dos pasadas: una
      // pantalla de carga oscura delante de una página clara no basta. Sus fondos con imagen
      // tampoco se tocan: ya son parte de su tema oscuro.
      var gloomy = !forced && t.seen - t.light > stacks.length / 2;
      if (gloomy && !dark && !own && ++darkPasses >= 2) {
        own = true;
        sheet.insertRule('*,*::before,*::after{color-scheme:dark!important}', 0);
      }
      if (gloomy || own) { return; }
      all.forEach(function (e) { dim(e, stacks, W, H, e === root || e === body); });
    }

    return {
      pass: pass,
      again: function () {
        clearTimeout(timer);
        timer = setTimeout(function () { try { pass(); } catch (e) { /* igual */ } }, 1500);
      },
      off: function () {
        alive = false;
        clearTimeout(timer);
        d.adoptedStyleSheets = Array.from(d.adoptedStyleSheets).filter(function (s) { return s !== sheet; });
        done.forEach(function (_, e) { e.removeAttribute('data-tn-noche'); });
        delete d[key];
      }
    };
  }
})
