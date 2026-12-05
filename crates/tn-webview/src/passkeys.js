// Gancho de passkeys: corre en el documento principal de las páginas seguras (ver `passkeys.rs`).
// Pregunta a TECNO NAV antes de que la página pida o cree una passkey. No firma ni guarda nada: la
// respuesta siempre sale de las funciones originales del motor. Sin sondeos ni temporizadores.
(function () {
  'use strict';
  var W = window, cw = W.chrome && W.chrome.webview, PC = W.PublicKeyCredential, CC = W.CredentialsContainer;
  if (W.top !== W || !W.isSecureContext || !cw || !PC || !CC || cw.tnpk) { return; }
  if (location.protocol !== 'https:' && location.hostname !== 'localhost') { return; }
  if (location.origin === '@INTERNO@') { return; }
  try { Object.defineProperty(cw, 'tnpk', { value: true }); } catch (e) { return; }

  var post = cw.postMessage.bind(cw), apply = Reflect.apply, assign = Object.assign;
  var get0 = CC.prototype.get, make0 = CC.prototype.create, cond0 = PC.isConditionalMediationAvailable;
  var waits = Object.create(null);
  // Lo que el autenticador del motor no da, o es de otra clase de llave: se deja pasar.
  var EXT = ['prf', 'largeBlob', 'payment', 'credBlob', 'hmacCreateSecret', 'enforceCredentialProtectionPolicy', 'remoteDesktopClientOverride'];
  var KINDS = ['password', 'federated', 'identity', 'otp', 'digital', 'uiMode'];

  cw.addEventListener('message', function (e) {
    var d = e.data, f = d && typeof d === 'object' && typeof d.tnpk === 'number' && waits[d.tnpk];
    if (f) { f(d.r); }
  });
  // «Atrás» puede traer la página tal como quedó: TECNO NAV ya olvidó sus pedidos.
  W.addEventListener('pageshow', function (e) {
    if (!e.persisted) { return; }
    Object.keys(waits).forEach(function (id) {
      var f = waits[id];
      delete waits[id];
      f('no');
    });
  });

  function b64(v) {
    var a = ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength)
      : v instanceof ArrayBuffer ? new Uint8Array(v) : [], s = '', i;
    if (!a.length || a.length > 1023) { throw 0; }
    for (i = 0; i < a.length; i++) { s += String.fromCharCode(a[i]); }
    return btoa(s);
  }
  function host(v) {
    v = v === undefined || v === null ? location.hostname : String(v);
    if (!/^[a-z0-9.-]{1,253}$/.test(v)) { throw 0; }
    return v;
  }
  function has(o, names) { return !!o && names.some(function (n) { return !!o[n]; }); }
  function key(o, modes) {
    var k = o && o.publicKey, m = o && o.mediation;
    if (!k || has(o, KINDS) || (m !== undefined && modes.indexOf(m) < 0) || has(k.extensions, EXT)) { return null; }
    if (k.hints && k.hints[0] === 'security-key') { return null; }
    return k;
  }
  function forGet(o) {
    try {
      var k = key(o, ['optional', 'required', 'conditional']);
      if (!k) { return null; }
      var ids = k.allowCredentials ? Array.from(k.allowCredentials) : [];
      if (ids.length > 64) { return null; }
      return {
        t: 'g', rp: host(k.rpId), c: o.mediation === 'conditional',
        ids: ids.map(function (c) { return b64(c.id); })
      };
    } catch (e) { return null; }
  }
  function forMake(o) {
    try {
      var k = key(o, ['optional', 'required']);
      if (!k) { return null; }
      var s = k.authenticatorSelection, algs = k.pubKeyCredParams ? Array.from(k.pubKeyCredParams) : [];
      if (s && s.authenticatorAttachment === 'cross-platform') { return null; }
      if (algs.length && !algs.some(function (p) { return p.alg === -7; })) { return null; }
      var u = String((k.user && (k.user.name || k.user.displayName)) || '');
      return { t: 'c', rp: host(k.rp && k.rp.id), u: u.replace(/[\u0000-\u001f\u007f\ud800-\udfff]/g, '').slice(0, 128) };
    } catch (e) { return null; }
  }
  // La creación va con llave descubrible, en este equipo y sin certificado del fabricante.
  function forced(o) {
    var k = o.publicKey, a = k.authenticatorSelection, p = {}, s = { residentKey: 'required', requireResidentKey: true };
    ['rp', 'user', 'challenge', 'pubKeyCredParams', 'timeout', 'excludeCredentials', 'extensions'].forEach(function (n) {
      if (k[n] !== undefined) { p[n] = k[n]; }
    });
    if (a && a.userVerification !== undefined) { s.userVerification = a.userVerification; }
    p.authenticatorSelection = s;
    p.attestation = 'none';
    var q = { publicKey: p };
    if (o.signal) { q.signal = o.signal; }
    return q;
  }
  function ask(m, f) {
    var id;
    do { id = crypto.getRandomValues(new Uint32Array(1))[0]; } while (!id || waits[id]);
    m.tnpk = 1;
    m.i = id;
    waits[id] = f;
    try { post(m); } catch (e) { delete waits[id]; f('pass'); }
    return id;
  }
  function end(id) {
    delete waits[id];
    try { post({ tnpk: 1, t: 'x', i: id }); } catch (e) { }
  }
  function no() {
    return new DOMException('The operation either timed out or was not allowed.', 'NotAllowedError');
  }
  // Espera la respuesta; si la página se arrepiente antes, se acaba ahí.
  function wait(s, bad, m, f) {
    var open = true, id;
    function stop() {
      if (!open) { return; }
      open = false;
      end(id);
      bad(s.reason);
    }
    if (s) { s.addEventListener('abort', stop, { once: true }); }
    id = ask(m, function (r) {
      if (open) {
        open = false;
        if (s) { s.removeEventListener('abort', stop); }
        f(r, true, id);
      } else { f(r, false, id); }
    });
  }

  function modal(self, o, m) {
    return new Promise(function (ok, bad) {
      wait(o.signal, bad, m, function (r, first, id) {
        if (!first) { return; }
        if (r !== 'go') { delete waits[id]; }
        if (r === 'no') { bad(no()); return; }
        var p = apply(get0, self, [o]);
        if (r === 'go') {
          var fin = function () { end(id); };
          p.then(fin, fin);
        }
        ok(p);
      });
    });
  }

  // Pedido que espera en el campo (autocompletado): el original queda puesto por si la persona usa
  // Windows; al elegir la passkey de la bóveda se suelta y se pide de nuevo.
  function quiet(self, o, m) {
    return new Promise(function (ok, bad) {
      var s = o.signal, done = false, take = false, id = 0, c = new AbortController(), native = null;
      if (s) {
        s.addEventListener('abort', function () {
          if (done) { return; }
          done = true;
          if (id) { end(id); }
          c.abort(s.reason);
          bad(s.reason);
        }, { once: true });
      }
      Promise.resolve(cond0 ? apply(cond0, PC, []) : false).catch(function () { return false; }).then(function (yes) {
        if (done) { return; }
        if (yes) {
          native = apply(get0, self, [assign({}, o, { signal: c.signal })]);
          native.then(function (v) {
            if (done) { return; }
            done = true;
            end(id);
            ok(v);
          }, function (e) {
            if (done || take) { return; }
            // Windows ya no espera en el campo: la bóveda sí.
            if (e && (e.name === 'NotAllowedError' || e.name === 'NotSupportedError')) { return; }
            done = true;
            end(id);
            bad(e);
          });
        }
        id = ask(m, function (r) {
          if (done || take || r !== 'go') { return; }
          take = true;
          c.abort();
          Promise.resolve(native).catch(function () { }).then(function () {
            if (done) { return; }
            done = true;
            var again = assign({}, o), fin = function () { end(id); };
            delete again.mediation;
            var p = apply(get0, self, [again]);
            p.then(fin, fin);
            ok(p);
          });
        });
      });
    });
  }

  function make(self, o, m) {
    return new Promise(function (ok, bad) {
      var kept, saved = new Promise(function (f) { kept = f; });
      wait(o.signal, bad, m, function (r, first, id) {
        if (!first) { kept(r); return; }
        if (r !== 'go') { delete waits[id]; }
        if (r === 'no') { bad(no()); return; }
        if (r !== 'go') { ok(apply(make0, self, [o])); return; }
        apply(make0, self, [forced(o)]).then(function (v) {
          // El sitio solo la recibe cuando ya quedó guardada en la bóveda.
          saved.then(function (how) {
            end(id);
            if (how === 'saved') { ok(v); } else { bad(no()); }
          });
        }, function (e) {
          end(id);
          bad(e);
        });
      });
    });
  }

  var hooks = {
    get() {
      var o = arguments[0], m = forGet(o);
      if (!m || (o.signal && o.signal.aborted)) { return apply(get0, this, arguments); }
      return m.c ? quiet(this, o, m) : modal(this, o, m);
    },
    create() {
      var o = arguments[0], m = forMake(o);
      if (!m || (o.signal && o.signal.aborted)) { return apply(make0, this, arguments); }
      return make(this, o, m);
    }
  };
  function put(where, name, value) {
    try {
      Object.defineProperty(where, name, { value: value, writable: true, enumerable: true, configurable: true });
    } catch (e) { }
  }
  put(CC.prototype, 'get', hooks.get);
  put(CC.prototype, 'create', hooks.create);
  function yes() { return Promise.resolve(true); }
  put(PC, 'isUserVerifyingPlatformAuthenticatorAvailable', { isUserVerifyingPlatformAuthenticatorAvailable() { return yes(); } }.isUserVerifyingPlatformAuthenticatorAvailable);
  put(PC, 'isConditionalMediationAvailable', { isConditionalMediationAvailable() { return yes(); } }.isConditionalMediationAvailable);
  var caps0 = PC.getClientCapabilities;
  if (caps0) {
    put(PC, 'getClientCapabilities', {
      getClientCapabilities() {
        return apply(caps0, this, arguments).then(function (r) {
          return assign({}, r, { conditionalGet: true, passkeyPlatformAuthenticator: true, userVerifyingPlatformAuthenticator: true });
        });
      }
    }.getClientCapabilities);
  }
})();
