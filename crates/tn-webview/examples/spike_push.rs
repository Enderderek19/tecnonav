//! SPIKE (prueba, no es parte del producto): ¿puede TECNO NAV entregar un push al trabajador
//! de servicio de una página sin el servicio de push del motor?
//!
//! WebView2 no trae servicio de push: `pushManager.subscribe()` falla con «AbortError:
//! Registration failed - push service error» (WebView2Feedback #5051). Esta prueba mide las
//! piezas de un reemplazo que no obliga a cambiar la página:
//!
//! 1. `WebResourceRequested` ve la descarga del guion del trabajador (cabecera
//!    `Service-Worker: script`) y puede responder con un envoltorio: un guion propio y luego
//!    `importScripts` del original, que baja sin cabecera y sin tocar.
//! 2. El guion propio guarda los `push` de la página y, al navegar a `/__tecnonav_push`
//!    dentro de su alcance, les entrega un evento con los datos que pide a
//!    `/__tecnonav_pull` (lo responde TECNO NAV, no la red).
//! 3. `showNotification` del trabajador: ¿llega a `NotificationReceived` del motor?
//!
//! Servidor HTTP mínimo con `std::net` en localhost (contexto seguro). Ventana fuera de
//! pantalla (x = -32000) y sin activar. Datos en `D:\TECNONAV-BUILD\spike\push\datos`.
//! Uso: `cargo run -p tn-webview --example spike_push`.

use std::{
    cell::RefCell,
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, CoTaskMemPWSTR,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DevToolsProtocolEventReceivedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_13,
        ICoreWebView2_22, ICoreWebView2_24, ICoreWebView2Controller, ICoreWebView2Environment,
        ICoreWebView2Profile4, ICoreWebView2WebResourceRequestedEventArgs2,
    },
    NotificationReceivedEventHandler, PermissionRequestedEventHandler,
    SetPermissionStateCompletedHandler, WebResourceRequestedEventHandler,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG,
                PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
                TranslateMessage, WM_DESTROY, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
            },
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

const PORT: u16 = 18_441;
const ORIGIN: &str = "http://localhost:18441";
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\spike\push\datos";

/// Lo que TECNO NAV entrega como cuerpo del push (en la versión real, el mensaje descifrado).
const PAYLOAD: &str =
    r#"{"title":"Prueba de laboratorio TECNO NAV","body":"push entregado por TECNO NAV"}"#;

/// Página de prueba: pide permiso, registra el trabajador y prueba el push del motor.
const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>push</title><body>prueba
<script>
(async () => {
  const L = m => fetch('/log?m=' + encodeURIComponent('pagina ' + m));
  try {
    if (location.search.includes('update')) {
      const reg = await navigator.serviceWorker.getRegistration();
      await reg.update().then(() => L('update ok'), e => L('update error ' + e));
      await new Promise(r => setTimeout(r, 2000));
      await L('tras update: installing=' + !!reg.installing + ' waiting=' + !!reg.waiting + ' active=' + (reg.active && reg.active.scriptURL));
      await L('listo2');
      return;
    }
    const p = await Notification.requestPermission();
    await L('permiso ' + p);
    const reg = await navigator.serviceWorker.register('/sw.js');
    await navigator.serviceWorker.ready;
    await L('trabajador listo');
    try {
      await reg.pushManager.subscribe({ userVisibleOnly: true,
        applicationServerKey: 'BEl62iUYgUivxIkv69yViEuiBIa-Ib9-SkvMeAtA3LFgDzkrxZJjSgSnfckjBJuBkr3qBUYIHBQFLXYp5Nksh8U' });
      await L('subscribe del motor: ok');
    } catch (e) { await L('subscribe del motor: ' + e.name + ' ' + e.message); }
    await L('listo');
  } catch (e) { await L('error ' + e); }
})();
</script>"#;

/// Trabajador de la página, como lo escribiría cualquier sitio. No sabe de TECNO NAV.
const SITE_SW: &str = r#"
self.addEventListener('install', e => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
self.addEventListener('push', e => {
  const d = e.data ? e.data.json() : {};
  fetch('/log?m=' + encodeURIComponent('sitio recibio push: ' + d.title));
  e.waitUntil(self.registration.showNotification(d.title, { body: d.body, tag: 't' })
    .then(() => self.registration.getNotifications())
    .then(n => fetch('/log?m=' + encodeURIComponent('sitio showNotification ok, activas ' + n.length)),
          err => fetch('/log?m=' + encodeURIComponent('sitio showNotification error ' + err))));
});
"#;

/// Envoltorio que TECNO NAV pone delante del trabajador de la página.
const SHIM: &str = r#"
if (!self.__tecnonavPush) {
  self.__tecnonavPush = 1;
  (() => {
    const L = m => fetch('/log?m=' + encodeURIComponent('envoltorio ' + m));
    const listeners = [];
    const add = self.addEventListener.bind(self);
    self.addEventListener = function (type, fn, opts) {
      if (type === 'push') { listeners.push(fn); return; }
      return add(type, fn, opts);
    };
    let onpush = null;
    Object.defineProperty(self, 'onpush', { get: () => onpush, set: f => { onpush = f; }, configurable: true });
    const data = buf => {
      const b = new Uint8Array(buf);
      const t = new TextDecoder().decode(b);
      return { text: () => t, json: () => JSON.parse(t), arrayBuffer: () => b.buffer.slice(0),
               blob: () => new Blob([b]), bytes: () => b.slice() };
    };
    const deliver = async () => {
      const r = await fetch('/__tecnonav_pull', { cache: 'no-store' });
      const buf = await r.arrayBuffer();
      const waits = [];
      const ev = { type: 'push', data: data(buf), waitUntil: p => { waits.push(Promise.resolve(p)); } };
      for (const f of listeners.concat(onpush ? [onpush] : [])) {
        try { typeof f === 'function' ? f.call(self, ev) : f.handleEvent(ev); }
        catch (e) { L('error en el push del sitio ' + e); }
      }
      await Promise.allSettled(waits);
      await L('entregado a ' + listeners.length + ' oyentes');
    };
    add('fetch', e => {
      const u = new URL(e.request.url);
      if (u.origin !== self.location.origin || u.pathname !== '/__tecnonav_push') return;
      e.stopImmediatePropagation();
      e.respondWith(deliver().then(
        () => new Response('<!doctype html><title>ok</title>ok', { headers: { 'content-type': 'text/html' } }),
        err => new Response('error ' + err)));
    });
    L('cargado');
  })();
  importScripts(self.location.href + (self.location.search ? '&' : '?') + '__tecnonav_original=1');
}
"#;

/// Paso de la prueba, compartido entre el servidor y el hilo de interfaz.
static STEP: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static KEEP: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
    static CORE: RefCell<Option<ICoreWebView2>> = const { RefCell::new(None) };
    static T0: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

fn log(msg: &str) {
    let ms = T0.with(|t| t.borrow().map(|t| t.elapsed().as_millis()).unwrap_or(0));
    println!("[{ms:>6} ms] {msg}");
}

fn read_pwstr(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut raw = PWSTR::null();
    if read(&mut raw).is_err() || raw.is_null() {
        return String::new();
    }
    CoTaskMemPWSTR::from(raw).to_string()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' => out.push(b' '),
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---------------------------------------------------------------- servidor

fn handle(mut stream: TcpStream, logs: &Arc<Mutex<Vec<String>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = [0u8; 8192];
    let mut len = 0;
    loop {
        match stream.read(&mut buf[len..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                len += read;
                if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") || len == buf.len() {
                    break;
                }
            }
        }
    }
    let text = String::from_utf8_lossy(&buf[..len]);
    let target = text
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    let sw_header = text
        .lines()
        .any(|l| l.to_ascii_lowercase().starts_with("service-worker:"));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (status, ctype, body) = match path {
        "/" => ("200 OK", "text/html; charset=utf-8", PAGE.to_owned()),
        "/sw.js" => {
            println!("        servidor: /sw.js con cabecera Service-Worker = {sw_header}");
            ("200 OK", "text/javascript", SITE_SW.to_owned())
        }
        "/log" => {
            let m = percent_decode(query.strip_prefix("m=").unwrap_or(query));
            println!("        registro: {m}");
            if m.contains("pagina listo2") {
                STEP.store(5, Ordering::SeqCst);
            } else if m.contains("pagina listo") {
                STEP.store(1, Ordering::SeqCst);
            }
            if m.contains("sitio showNotification") && cdp_mode() {
                println!("        (push entregado por CDP)");
            }
            if m.contains("envoltorio entregado") {
                let s = STEP.load(Ordering::SeqCst);
                STEP.store(if s < 5 { 3 } else { 7 }, Ordering::SeqCst);
            }
            if let Ok(mut l) = logs.lock() {
                l.push(m);
            }
            ("204 No Content", "text/plain", String::new())
        }
        "/__tecnonav_pull" => {
            println!(
                "        servidor: /__tecnonav_pull llegó a la red (TECNO NAV no lo interceptó)"
            );
            (
                "200 OK",
                "application/json",
                r#"{"title":"desde la red, no interceptado","body":"x"}"#.to_owned(),
            )
        }
        "/__tecnonav_push" => {
            println!("        servidor: /__tecnonav_push llegó a la red: el envoltorio ya no está");
            STEP.store(7, Ordering::SeqCst);
            ("404 Not Found", "text/plain", String::new())
        }
        other => {
            println!("        servidor: 404 {other}");
            ("404 Not Found", "text/plain", String::new())
        }
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn serve(addr: &str, logs: Arc<Mutex<Vec<String>>>) {
    let Ok(listener) = TcpListener::bind(addr) else {
        println!("aviso: no se pudo escuchar en {addr}");
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let logs = logs.clone();
            std::thread::spawn(move || handle(stream, &logs));
        }
    });
}

// ---------------------------------------------------------------- motor

fn respond(
    env: &ICoreWebView2Environment,
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2WebResourceRequestedEventArgs,
    body: &str,
    ctype: &str,
) -> windows::core::Result<()> {
    // SAFETY: el búfer vive durante la llamada; la función copia los bytes.
    let stream = unsafe { SHCreateMemStream(Some(body.as_bytes())) };
    let headers = HSTRING::from(format!("Content-Type: {ctype}\r\nCache-Control: no-store"));
    // SAFETY: interfaces COM válidas en su hilo; las cadenas viven durante la llamada.
    let response = unsafe {
        env.CreateWebResourceResponse(stream.as_ref(), 200, w!("OK"), PCWSTR(headers.as_ptr()))
    }?;
    // SAFETY: igual.
    unsafe { args.SetResponse(&response) }
}

fn wire(core: &ICoreWebView2, env: ICoreWebView2Environment) -> windows::core::Result<()> {
    let core22 = core.cast::<ICoreWebView2_22>()?;
    // SAFETY: interfaz COM válida en su hilo; literales estáticos.
    unsafe {
        core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )
    }?;
    let wrr = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: `args` válido en su hilo.
        let request = unsafe { args.Request() }?;
        // SAFETY: igual.
        let uri = read_pwstr(|out| unsafe { request.Uri(out) });
        if !uri.starts_with(ORIGIN) || uri.contains("/log?") {
            return Ok(());
        }
        let mut kind = COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS::default();
        if let Ok(a2) = args.cast::<ICoreWebView2WebResourceRequestedEventArgs2>() {
            // SAFETY: igual.
            let _ = unsafe { a2.RequestedSourceKind(&mut kind) };
        }
        // SAFETY: igual.
        let headers = unsafe { request.Headers() }?;
        // SAFETY: igual.
        let sw = read_pwstr(|out| unsafe { headers.GetHeader(w!("Service-Worker"), out) });
        log(&format!(
            "motor ve {} (origen {}, Service-Worker: {:?})",
            &uri[ORIGIN.len()..],
            kind.0,
            sw
        ));
        let path = &uri[ORIGIN.len()..];
        if path.starts_with("/sw.js") && sw == "script" && !cdp_mode() {
            log("  -> se responde con el envoltorio");
            respond(&env, &args, SHIM, "text/javascript")?;
        } else if path.starts_with("/__tecnonav_pull") {
            log("  -> TECNO NAV responde el contenido del push");
            respond(&env, &args, PAYLOAD, "application/json")?;
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: vista válida; el manejador vive mientras la vista.
    unsafe { core.add_WebResourceRequested(&wrr, &mut token) }?;

    let perm = PermissionRequestedEventHandler::create(Box::new(|_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = Default::default();
        // SAFETY: `args` válido en su hilo.
        let _ = unsafe { args.PermissionKind(&mut kind) };
        log(&format!("motor pide permiso {}", kind.0));
        // SAFETY: igual.
        unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW) }
    }));
    // SAFETY: igual.
    unsafe { core.add_PermissionRequested(&perm, &mut token) }?;

    match core.cast::<ICoreWebView2_24>() {
        Ok(core24) => {
            let notif = NotificationReceivedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                // SAFETY: `args` válido en su hilo.
                let origin = read_pwstr(|out| unsafe { args.SenderOrigin(out) });
                // SAFETY: igual.
                let n = unsafe { args.Notification() }?;
                // SAFETY: igual.
                let title = read_pwstr(|out| unsafe { n.Title(out) });
                // SAFETY: igual.
                let body = read_pwstr(|out| unsafe { n.Body(out) });
                log(&format!(
                    "NotificationReceived: origen {origin}, título «{title}», texto «{body}»"
                ));
                // Que el motor no muestre su aviso: la prueba no sale en pantalla.
                // SAFETY: igual.
                unsafe { args.SetHandled(true) }
            }));
            // SAFETY: igual.
            unsafe { core24.add_NotificationReceived(&notif, &mut token) }?;
            log("NotificationReceived conectado");
        }
        Err(e) => log(&format!("sin ICoreWebView2_24: {e}")),
    }
    Ok(())
}

fn navigate(url: &str) {
    CORE.with(|c| {
        if let Some(core) = c.borrow().as_ref() {
            let u = HSTRING::from(url);
            log(&format!("navega a {url}"));
            // SAFETY: vista válida en su hilo; `u` vive durante la llamada.
            let _ = unsafe { core.Navigate(PCWSTR(u.as_ptr())) };
        }
    });
}

fn cdp_mode() -> bool {
    std::env::var_os("SPIKE_CDP").is_some()
}

thread_local! {
    static REG_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn cdp(method: &str, params: &str) {
    let m = method.to_owned();
    CORE.with(|c| {
        if let Some(core) = c.borrow().as_ref() {
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, json| {
                    log(&format!("CDP {m}: {code:?} {json}"));
                    Ok(())
                }));
            let mh = HSTRING::from(method);
            let ph = HSTRING::from(params);
            // SAFETY: vista válida en su hilo; cadenas vivas durante la llamada.
            let _ = unsafe {
                core.CallDevToolsProtocolMethod(PCWSTR(mh.as_ptr()), PCWSTR(ph.as_ptr()), &handler)
            };
        }
    });
}

fn cdp_with(method: &str, params: &str, then: impl FnOnce(String) + 'static) {
    let m = method.to_owned();
    CORE.with(|c| {
        if let Some(core) = c.borrow().as_ref() {
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, json| {
                    log(&format!(
                        "CDP {m}: {code:?} {}",
                        &json[..json.len().min(160)]
                    ));
                    then(json);
                    Ok(())
                }));
            let mh = HSTRING::from(method);
            let ph = HSTRING::from(params);
            // SAFETY: vista válida en su hilo; cadenas vivas durante la llamada.
            let _ = unsafe {
                core.CallDevToolsProtocolMethod(PCWSTR(mh.as_ptr()), PCWSTR(ph.as_ptr()), &handler)
            };
        }
    });
}

fn cdp_session(session: &str, method: &str, params: &str) {
    let m = method.to_owned();
    CORE.with(|c| {
        if let Some(core) = c.borrow().as_ref() {
            let Ok(core11) =
                core.cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_11>()
            else {
                log("sin ICoreWebView2_11");
                return;
            };
            let handler =
                CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |code, json| {
                    log(&format!(
                        "CDP sesión {m}: {code:?} {}",
                        &json[..json.len().min(160)]
                    ));
                    Ok(())
                }));
            let sh = HSTRING::from(session);
            let mh = HSTRING::from(method);
            let ph = HSTRING::from(params);
            // SAFETY: vista válida en su hilo; cadenas vivas durante la llamada.
            let _ = unsafe {
                core11.CallDevToolsProtocolMethodForSession(
                    PCWSTR(sh.as_ptr()),
                    PCWSTR(mh.as_ptr()),
                    PCWSTR(ph.as_ptr()),
                    &handler,
                )
            };
        }
    });
}

fn field(json: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":\"");
    let i = json.find(&pat)? + pat.len();
    let rest = &json[i..];
    Some(rest[..rest.find('"')?].to_owned())
}

fn cdp_listen() {
    CORE.with(|c| {
        if let Some(core) = c.borrow().as_ref() {
            for name in [
                "ServiceWorker.workerRegistrationUpdated",
                "ServiceWorker.workerVersionUpdated",
            ] {
                let n = HSTRING::from(name);
                // SAFETY: vista válida en su hilo.
                let Ok(rx) = (unsafe { core.GetDevToolsProtocolEventReceiver(PCWSTR(n.as_ptr())) })
                else {
                    continue;
                };
                let label = name.to_owned();
                let h =
                    DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        // SAFETY: `args` válido en su hilo.
                        let json = read_pwstr(|out| unsafe { args.ParameterObjectAsJson(out) });
                        log(&format!("evento {label}: {json}"));
                        if let Some(i) = json.find("\"registrationId\":\"") {
                            let rest = &json[i + 18..];
                            if let Some(end) = rest.find('"') {
                                let id = rest[..end].to_owned();
                                REG_ID.with(|r| {
                                    if r.borrow().is_none() {
                                        *r.borrow_mut() = Some(id);
                                    }
                                });
                            }
                        }
                        Ok(())
                    }));
                let mut token = 0;
                // SAFETY: receptor y manejador válidos.
                let _ = unsafe { rx.add_DevToolsProtocolEventReceived(&h, &mut token) };
                std::mem::forget(rx);
            }
        }
    });
}

thread_local! {
    static NEXT_AT: RefCell<Option<(u32, Instant)>> = const { RefCell::new(None) };
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let elapsed = T0.with(|t| t.borrow().map(|t| t.elapsed()).unwrap_or_default());
            let step = STEP.load(Ordering::SeqCst);
            let after = |ms: u64| {
                NEXT_AT.with(|n| {
                    let mut n = n.borrow_mut();
                    match *n {
                        Some((s, at)) if s == step => at.elapsed() > Duration::from_millis(ms),
                        _ => {
                            *n = Some((step, Instant::now()));
                            false
                        }
                    }
                })
            };
            match step {
                1 if cdp_mode() && after(300) => {
                    STEP.store(10, Ordering::SeqCst);
                    cdp_listen();
                    if let Ok(extra) = std::env::var("SPIKE_PRE") {
                        for call in extra.split(';') {
                            if let Some((m, p)) = call.split_once(' ') {
                                cdp(m, p);
                            }
                        }
                    }
                    cdp("ServiceWorker.enable", "{}");
                }
                10 if after(1000) => {
                    STEP.store(11, Ordering::SeqCst);
                    if std::env::var_os("SPIKE_DISABLE").is_some() {
                        cdp("ServiceWorker.disable", "{}");
                    }
                    if std::env::var_os("SPIKE_NOSTOP").is_none() {
                        cdp("ServiceWorker.stopAllWorkers", "{}");
                    }
                }
                11 if std::env::var_os("SPIKE_START").is_some() && after(1500) => {
                    STEP.store(13, Ordering::SeqCst);
                    cdp(
                        "ServiceWorker.startWorker",
                        &format!(r#"{{"scopeURL":"{ORIGIN}/"}}"#),
                    );
                }
                13 if after(1500) => {
                    cdp_with("Target.getTargets", "{}", |json| {
                        let Some(i) = json.find("\"type\":\"service_worker\"") else {
                            return;
                        };
                        let start = json[..i].rfind('{').unwrap_or(0);
                        let Some(target) = field(&json[start..], "targetId") else {
                            return;
                        };
                        cdp_with(
                            "Target.attachToTarget",
                            &format!(r#"{{"targetId":"{target}","flatten":true}}"#),
                            |json| {
                                if let Some(session) = field(&json, "sessionId") {
                                    cdp_session(&session, "Runtime.runIfWaitingForDebugger", "{}");
                                }
                            },
                        );
                    });
                    STEP.store(11, Ordering::SeqCst);
                    NEXT_AT.with(|n| {
                        *n.borrow_mut() = Some((11, Instant::now() - Duration::from_secs(5)))
                    });
                    // SAFETY: solo cambia una variable de entorno de este proceso de prueba.
                    unsafe { std::env::remove_var("SPIKE_START") };
                }
                11 if after(1500) => {
                    STEP.store(12, Ordering::SeqCst);
                    let id = REG_ID.with(|r| r.borrow().clone()).unwrap_or_default();
                    let data = PAYLOAD.replace('"', "\\\"");
                    cdp(
                        "ServiceWorker.deliverPushMessage",
                        &format!(
                            r#"{{"origin":"{ORIGIN}/","registrationId":"{id}","data":"{data}"}}"#
                        ),
                    );
                }
                12 if after(12000) => {
                    // SAFETY: sin precondiciones.
                    unsafe { PostQuitMessage(0) };
                }
                1 if after(800) => {
                    STEP.store(2, Ordering::SeqCst);
                    navigate(&format!("{ORIGIN}/__tecnonav_push"));
                }
                3 if after(1500) => {
                    STEP.store(4, Ordering::SeqCst);
                    navigate(&format!("{ORIGIN}/?update=1"));
                }
                5 if after(800) => {
                    STEP.store(6, Ordering::SeqCst);
                    navigate(&format!("{ORIGIN}/__tecnonav_push?n=2"));
                }
                7 if after(2000) => {
                    // SAFETY: sin precondiciones.
                    unsafe { PostQuitMessage(0) };
                }
                _ => {}
            }
            if elapsed > Duration::from_secs(40) {
                log("tope de 40 s");
                // SAFETY: sin precondiciones.
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: sin precondiciones.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: reenvío estándar al procedimiento por defecto.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;
    let _ = std::fs::remove_dir_all(DATA_DIR);
    std::fs::create_dir_all(DATA_DIR)?;
    T0.with(|t| *t.borrow_mut() = Some(Instant::now()));

    let logs = Arc::new(Mutex::new(Vec::new()));
    serve(&format!("127.0.0.1:{PORT}"), logs.clone());
    serve(&format!("[::1]:{PORT}"), logs.clone());

    // SAFETY: sin precondiciones.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnSpikePush"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estáticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase".into());
    }
    // SAFETY: la clase está registrada; fuera de pantalla, sin activar, sin botón en la barra.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnSpikePush"),
            w!("spike push"),
            WS_OVERLAPPEDWINDOW,
            -32000,
            -32000,
            800,
            600,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `hwnd` es la ventana recién creada; no le quita el foco a nadie.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }

    let folder = HSTRING::from(Path::new(DATA_DIR).as_os_str());
    let env_handler =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |code, env| {
            code?;
            let env = env
                .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?;
            let env2 = env.clone();
            let ctl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |code, controller| {
                    code?;
                    let controller = controller.ok_or_else(|| {
                        windows::core::Error::from(windows::Win32::Foundation::E_POINTER)
                    })?;
                    // SAFETY: controlador recién creado en este hilo.
                    let core = unsafe { controller.CoreWebView2() }?;
                    // SAFETY: igual.
                    unsafe { controller.SetIsVisible(true) }?;
                    // SAFETY: entorno válido en su hilo.
                    let ver = read_pwstr(|out| unsafe { env2.BrowserVersionString(out) });
                    log(&format!("runtime {ver}"));
                    KEEP.with(|k| *k.borrow_mut() = Some(controller));
                    wire(&core, env2.clone())?;
                    let profile = core.cast::<ICoreWebView2_13>()?;
                    // SAFETY: igual.
                    let profile = unsafe { profile.Profile() }?.cast::<ICoreWebView2Profile4>()?;
                    let done = SetPermissionStateCompletedHandler::create(Box::new(|code| {
                        log(&format!("permiso de avisos fijado: {code:?}"));
                        navigate(&format!("{ORIGIN}/"));
                        Ok(())
                    }));
                    let origin = HSTRING::from(ORIGIN);
                    // SAFETY: perfil, origen y manejador válidos durante la llamada.
                    unsafe {
                        profile.SetPermissionState(
                            COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
                            PCWSTR(origin.as_ptr()),
                            COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                            &done,
                        )
                    }?;
                    CORE.with(|c| *c.borrow_mut() = Some(core));
                    // Temporizador solo de la prueba.
                    // SAFETY: `hwnd` es la ventana de este hilo.
                    unsafe { SetTimer(Some(hwnd), 1, 50, None) };
                    Ok(())
                },
            ));
            // SAFETY: `hwnd` es una ventana válida; el manejador vive hasta su invocación.
            unsafe { env.CreateCoreWebView2Controller(hwnd, &ctl_handler) }?;
            Ok(())
        }));
    // SAFETY: `folder` vive durante la llamada; el manejador hasta su invocación.
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, None, &env_handler)
    }?;

    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar en el hilo que creó la ventana.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` fue llenado por `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    KEEP.with(|k| {
        if let Some(c) = k.borrow_mut().take() {
            // SAFETY: controlador válido en su hilo.
            let _ = unsafe { c.Close() };
        }
    });
    CORE.with(|c| *c.borrow_mut() = None);
    println!("--- fin");
    Ok(())
}
