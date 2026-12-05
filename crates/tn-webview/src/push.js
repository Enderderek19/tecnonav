// Gancho de avisos push: corre en el documento principal de las páginas seguras (ver `push.rs`).
// El motor no trae servicio de push (WebView2Feedback #5051): `subscribe()` fallaba siempre con
// «AbortError: Registration failed - push service error». Aquí `PushManager` le pide la
// suscripción a TECNO NAV, que la crea en el servicio de push de Mozilla (el de Firefox) y entrega
// los avisos al trabajador de servicio de la página. La página no cambia nada. Sin sondeos ni temporizadores.
(function () {
  'use strict';
  var W = window, cw = W.chrome && W.chrome.webview;
  var PM = W.PushManager, PS = W.PushSubscription, SWR = W.ServiceWorkerRegistration;
  if (W.top !== W || !W.isSecureContext || !cw || !PM || !PS || !SWR || cw.tnpu) { return; }
  if (location.origin === '@INTERNO@') { return; }
  try { Object.defineProperty(cw, 'tnpu', { value: true }); } catch (e) { return; }

  var post = cw.postMessage.bind(cw), next = 1, waits = Object.create(null);
  var scopes = new WeakMap();
  var getPM = Object.getOwnPropertyDescriptor(SWR.prototype, 'pushManager');

  cw.addEventListener('message', function (e) {
    var d = e.data, f = d && typeof d === 'object' && typeof d.tnpu === 'number' && waits[d.tnpu];
    if (f) { delete waits[d.tnpu]; f(d); }
  });

  function ask(t, scope, key) {
    return new Promise(function (resolve, reject) {
      var id = next++;
      waits[id] = function (d) {
        if (d.e) { reject(new DOMException(d.m || 'Registration failed', d.e)); } else { resolve(d.r || null); }
      };
      var msg = { tnpu: id, t: t, sc: scope };
      if (key) { msg.k = key; }
      post(msg);
    });
  }

  function b64url(v) {
    if (typeof v === 'string') {
      return v.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
    }
    var a = ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength)
      : v instanceof ArrayBuffer ? new Uint8Array(v) : null, s = '', i;
    if (!a) { return ''; }
    for (i = 0; i < a.length; i++) { s += String.fromCharCode(a[i]); }
    return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }
  function bytes(text) {
    var s = atob(text.replace(/-/g, '+').replace(/_/g, '/')), a = new Uint8Array(s.length), i;
    for (i = 0; i < s.length; i++) { a[i] = s.charCodeAt(i); }
    return a.buffer;
  }

  function subscription(r, scope) {
    var sub = Object.create(PS.prototype), keys = r.keys;
    var options = { userVisibleOnly: true, applicationServerKey: bytes(r.serverKey) };
    function own(name, value) { Object.defineProperty(sub, name, { value: value, enumerable: true }); }
    own('endpoint', r.endpoint);
    own('expirationTime', null);
    own('options', options);
    own('getKey', function (name) {
      return name === 'p256dh' ? bytes(keys.p256dh) : name === 'auth' ? bytes(keys.auth) : null;
    });
    own('toJSON', function () {
      return { endpoint: r.endpoint, expirationTime: null, keys: { p256dh: keys.p256dh, auth: keys.auth } };
    });
    own('unsubscribe', function () { return ask('d', scope).then(function () { return true; }); });
    return sub;
  }

  function scopeOf(pm) { return scopes.get(pm) || (location.origin + '/'); }

  if (getPM && getPM.get) {
    Object.defineProperty(SWR.prototype, 'pushManager', {
      configurable: true, enumerable: getPM.enumerable,
      get: function () {
        var pm = getPM.get.call(this);
        if (pm && !scopes.has(pm)) { scopes.set(pm, this.scope); }
        return pm;
      }
    });
  }

  function state() {
    var p = W.Notification ? Notification.permission : 'denied';
    return p === 'default' ? 'prompt' : p;
  }

  PM.prototype.permissionState = function () { return Promise.resolve(state()); };

  PM.prototype.getSubscription = function () {
    var scope = scopeOf(this);
    return ask('g', scope).then(function (r) { return r ? subscription(r, scope) : null; });
  };

  PM.prototype.subscribe = function (options) {
    var scope = scopeOf(this), o = options || {};
    if (o.userVisibleOnly !== true) {
      return Promise.reject(new DOMException('Registration failed - userVisibleOnly must be true', 'NotAllowedError'));
    }
    var key = o.applicationServerKey ? b64url(o.applicationServerKey) : '';
    if (!key) {
      return Promise.reject(new DOMException('Registration failed - missing applicationServerKey', 'AbortError'));
    }
    var asked = state() === 'prompt' ? Notification.requestPermission() : Promise.resolve();
    return asked.then(function () {
      if (state() !== 'granted') {
        throw new DOMException('Registration failed - permission denied', 'NotAllowedError');
      }
      return ask('s', scope, key);
    }).then(function (r) { return subscription(r, scope); });
  };
})();
