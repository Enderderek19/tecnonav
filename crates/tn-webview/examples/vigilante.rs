//! LABORATORIO G12 (prueba, no es parte del producto): vigilante de acceso de `WebView`
//! (`watch_logins`, `stop_watching_logins`, `fill_one_time_code`).
//!
//! Casos, contra paginas locales en `127.0.0.1` (valores ficticios). Los clics y el texto van por
//! el protocolo de depuracion (`Input.dispatchMouseEvent`, `Input.insertText`), asi que son
//! eventos de CONFIANZA, como los de una persona:
//! 1. Busqueda: `has_identifier_field` y `has_one_time_code_field` segun la pagina.
//! 2. Eventos sinteticos de la pagina (`dispatchEvent`, `isTrusted=false`): se ignoran.
//! 3. Un iframe de otro origen con su propio formulario: no informa nada (y se comprueba que el
//!    formulario del iframe si recibio la interaccion).
//! 4. Clic en el campo con rectangulo (comparado con `getBoundingClientRect` por el devicePixelRatio),
//!    envio por clic y por Enter; el origen es el del navegador; llamar dos veces a
//!    `watch_logins` no duplica avisos.
//! 5. La pagina no ve el enlace ni el guion.
//! 6. Acceso en dos pasos: `Identifier` sin contrasena.
//! 7. Campo de codigo: `Focused(OneTimeCode)`; `fill_one_time_code` con origen ajeno, codigo malo
//!    y origen exacto.
//! 8. Tras navegar no queda vigilante hasta pedirlo de nuevo; tras pedirlo vuelve a avisar.
//! 9. `stop_watching_logins`: no avisa mas.
//!
//! Los casos 2b y 4f a 4h son de la revision G12: `requestSubmit()` sin gesto o con el gesto ya
//! gastado no avisa, un gesto vale para un envio, y el clic en la etiqueta de un campo no abre el
//! panel.
//!
//! La ventana nace FUERA de la pantalla (x = -32000), sin activar y como ventana de herramientas;
//! nunca se llama a `focus()` de la vista. Datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\g12`. Termina sola (limite 150 s); codigo 0 si todo pasa.
//!
//! Uso: `cargo run -p tn-webview --example vigilante`.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use tn_webview::{Environment, FillError, LoginFieldKind, LoginWatchEvent, WebView, WebViewEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, MSG,
            PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
            TranslateMessage, WM_DESTROY, WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};

const PORT_A: u16 = 18_461; // paginas principales
const PORT_B: u16 = 18_462; // iframe: otro origen
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g12";
/// Valores ficticios: nunca una contrasena real.
const USUARIO: &str = "ana@ejemplo.test";
const CLAVE: &str = "Cl4ve-segura;x";
const TICK_MS: u32 = 250;
const LIMITE_TICKS: u32 = 150_000 / TICK_MS;

const PAGINA_LOGIN: &str = "<!doctype html><title>g12 login</title>\
<style>body{margin:0}input,button{display:block;margin:12px;width:300px;height:30px}</style>\
<form id=f><input id=u type=email autocomplete=username>\
<input id=p type=password autocomplete=current-password>\
<button id=go type=submit>Entrar</button>\
<label id=l for=p style='display:block;width:200px;height:30px'>Clave</label></form>\
<iframe id=ifr src=\"http://127.0.0.1:18462/hijo.html\" width=400 height=140></iframe>\
<script>\
document.getElementById('f').addEventListener('submit',function(e){e.preventDefault()});\
window.__sintetico=function(){\
var u=document.getElementById('u'),p=document.getElementById('p'),f=document.getElementById('f');\
u.dispatchEvent(new FocusEvent('focusin',{bubbles:true}));\
p.dispatchEvent(new FocusEvent('focusin',{bubbles:true}));\
u.value='x@x.test';p.value='falsa-1';\
f.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));\
p.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));\
u.value='';p.value='';return 'ok'};\
window.__pedir=function(){\
var p=document.getElementById('p'),f=document.getElementById('f'),v=p.value;\
for(var i=0;i<50;i++){p.value='falsa-'+i;f.requestSubmit()}\
p.value=v;return 'ok'};\
</script>";

/// Misma forma, sin iframe (pagina de despues de navegar).
const PAGINA_OTRA: &str = "<!doctype html><title>g12 otra</title>\
<style>body{margin:0}input,button{display:block;margin:12px;width:300px;height:30px}</style>\
<form id=f><input id=u type=email autocomplete=username>\
<input id=p type=password autocomplete=current-password>\
<button id=go type=submit>Entrar</button></form>\
<script>document.getElementById('f').addEventListener('submit',function(e){e.preventDefault()});</script>";

/// Primer paso de un acceso en dos pasos: solo correo.
const PAGINA_PASO1: &str = "<!doctype html><title>g12 paso 1</title>\
<style>body{margin:0}input,button{display:block;margin:12px;width:300px;height:30px}</style>\
<form id=f><input id=e type=email autocomplete=username>\
<button id=go type=submit>Siguiente</button></form>\
<script>document.getElementById('f').addEventListener('submit',function(e){e.preventDefault()});</script>";

/// Segundo paso: campo de codigo.
const PAGINA_OTP: &str = "<!doctype html><title>g12 codigo</title>\
<style>body{margin:0}input{display:block;margin:12px;width:300px;height:30px}</style>\
<input id=c autocomplete=one-time-code inputmode=numeric maxlength=6>";

/// Iframe de otro origen: su formulario informa el envio al servidor.
const PAGINA_HIJO: &str = "<!doctype html><title>hijo</title>\
<style>body{margin:0}input,button{display:block;width:200px;height:30px;margin:0}</style>\
<form id=f><input id=q type=password><button type=submit>ok</button></form>\
<script>document.getElementById('f').addEventListener('submit',function(e){e.preventDefault();\
fetch('/envio?v='+encodeURIComponent(document.getElementById('q').value)).catch(function(){})});</script>";

type Informes = Arc<Mutex<Vec<String>>>;
type Accion = Box<dyn FnOnce()>;

thread_local! {
    static CIERRES: Cell<usize> = const { Cell::new(0) };
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static DOM_LISTO_EN: Cell<Option<u32>> = const { Cell::new(None) };
    static INICIADO: Cell<bool> = const { Cell::new(false) };
    static PENDIENTES: RefCell<Vec<(u32, Accion)>> = const { RefCell::new(Vec::new()) };
    static RESULTADOS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    static INFORMES: RefCell<Option<Informes>> = const { RefCell::new(None) };
    static EVENTOS: RefCell<Vec<LoginWatchEvent>> = const { RefCell::new(Vec::new()) };
}

// ---------------------------------------------------------------------------------------------
// Servidor HTTP minimo
// ---------------------------------------------------------------------------------------------

fn atender(mut stream: TcpStream, puerto: u16, informes: &Informes) {
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return;
    };
    let peticion = String::from_utf8_lossy(&buf[..n]);
    let ruta = peticion.split_whitespace().nth(1).unwrap_or("/");
    let html = "text/html; charset=utf-8";
    let (tipo, cuerpo): (&str, String) = if puerto == PORT_A && ruta.starts_with("/login.html") {
        (html, PAGINA_LOGIN.to_owned())
    } else if puerto == PORT_A && ruta.starts_with("/otra.html") {
        (html, PAGINA_OTRA.to_owned())
    } else if puerto == PORT_A && ruta.starts_with("/paso1.html") {
        (html, PAGINA_PASO1.to_owned())
    } else if puerto == PORT_A && ruta.starts_with("/otp.html") {
        (html, PAGINA_OTP.to_owned())
    } else if puerto == PORT_B && ruta.starts_with("/hijo.html") {
        (html, PAGINA_HIJO.to_owned())
    } else if puerto == PORT_B && ruta.starts_with("/envio") {
        let valor = ruta.split_once("v=").map_or("", |(_, v)| v).to_owned();
        if let Ok(mut lista) = informes.lock() {
            lista.push(valor);
        }
        ("text/plain", "ok".to_owned())
    } else {
        ("text/plain", "no".to_owned())
    };
    let respuesta = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    );
    let _ = stream.write_all(respuesta.as_bytes());
}

fn servir(puerto: u16, informes: Informes) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", puerto))?;
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let informes = informes.clone();
            thread::spawn(move || atender(stream, puerto, &informes));
        }
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------------------------

/// Cadena de `"clave":"..."` (solo interpreta `\"` y `\\`).
fn cadena_json(json: &str, clave: &str) -> Option<String> {
    let marca = format!("\"{clave}\":\"");
    let inicio = json.find(&marca)? + marca.len();
    let mut salida = String::new();
    let mut chars = json.get(inicio..)?.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(salida),
            '\\' => salida.push(chars.next()?),
            otro => salida.push(otro),
        }
    }
    None
}

fn con_vista(accion: impl FnOnce(&WebView)) {
    VIEW.with(|slot| {
        if let Some(view) = slot.borrow().as_ref() {
            accion(view);
        } else {
            println!("  [sin vista]");
        }
    });
}

/// Ejecuta `accion` dentro de `ticks` ticks del temporizador.
fn despues(ticks: u32, accion: impl FnOnce() + 'static) {
    let en = TICK.with(Cell::get) + ticks;
    PENDIENTES.with(|p| p.borrow_mut().push((en, Box::new(accion))));
}

fn marcar(nombre: &str, ok: bool, detalle: &str) {
    RESULTADOS.with(|r| r.borrow_mut().push((nombre.to_owned(), ok)));
    println!(
        "==> {nombre}: {} | {detalle}",
        if ok { "OK" } else { "FALLA" }
    );
}

/// Evalua `expresion` en el mundo de la PAGINA y entrega el texto.
fn en_pagina(expresion: &str, hecho: impl FnOnce(String) + 'static) {
    let escapada = expresion.replace('\\', "\\\\").replace('"', "\\\"");
    let params = format!("{{\"expression\":\"{escapada}\",\"returnByValue\":true}}");
    con_vista(|view| {
        let _ = view.call_devtools_method("Runtime.evaluate", &params, move |r| {
            hecho(
                r.ok()
                    .and_then(|j| cadena_json(&j, "value"))
                    .unwrap_or_default(),
            );
        });
    });
}

fn cdp(metodo: &str, params: &str, hecho: impl FnOnce() + 'static) {
    con_vista(|view| {
        let _ = view.call_devtools_method(metodo, params, move |_| hecho());
    });
}

fn origen_a() -> String {
    format!("http://127.0.0.1:{PORT_A}")
}

/// Centro del elemento `id` (px CSS de la vista) como `(x, y)`.
fn centro(id: &str, hecho: impl FnOnce(i32, i32) + 'static) {
    let js = format!(
        "(function(){{var r=document.getElementById('{id}').getBoundingClientRect();\
         return Math.round(r.left+r.width/2)+','+Math.round(r.top+r.height/2)}})()"
    );
    en_pagina(&js, move |t| {
        let (x, y) = t.split_once(',').unwrap_or(("0", "0"));
        hecho(x.parse().unwrap_or(0), y.parse().unwrap_or(0));
    });
}

/// Clic de confianza en `(x, y)`.
fn clic(x: i32, y: i32, hecho: impl FnOnce() + 'static) {
    let pulsar = format!(
        "{{\"type\":\"mousePressed\",\"x\":{x},\"y\":{y},\"button\":\"left\",\"clickCount\":1}}"
    );
    let soltar = format!(
        "{{\"type\":\"mouseReleased\",\"x\":{x},\"y\":{y},\"button\":\"left\",\"clickCount\":1}}"
    );
    cdp("Input.dispatchMouseEvent", &pulsar, move || {
        cdp("Input.dispatchMouseEvent", &soltar, hecho);
    });
}

fn clic_en(id: &str, hecho: impl FnOnce() + 'static) {
    centro(id, move |x, y| clic(x, y, hecho));
}

fn escribir(texto: &str, hecho: impl FnOnce() + 'static) {
    cdp(
        "Input.insertText",
        &format!("{{\"text\":\"{texto}\"}}"),
        hecho,
    );
}

fn enter(hecho: impl FnOnce() + 'static) {
    let abajo = "{\"type\":\"keyDown\",\"key\":\"Enter\",\"code\":\"Enter\",\
                 \"windowsVirtualKeyCode\":13,\"text\":\"\\r\"}";
    let arriba =
        "{\"type\":\"keyUp\",\"key\":\"Enter\",\"code\":\"Enter\",\"windowsVirtualKeyCode\":13}";
    cdp("Input.dispatchKeyEvent", abajo, move || {
        cdp("Input.dispatchKeyEvent", arriba, hecho);
    });
}

fn ir(url: &str, hecho: impl FnOnce() + 'static) {
    con_vista(|view| {
        let _ = view.navigate(url);
    });
    despues(10, hecho);
}

fn vigilar() {
    con_vista(|view| {
        let resultado = view.watch_logins(|evento| {
            EVENTOS.with(|e| e.borrow_mut().push(evento));
        });
        if let Err(err) = resultado {
            println!("  watch_logins fallo: {err}");
        }
    });
}

/// Los avisos desde la ultima vez, sin los `Left` (cerrar el panel), que se cuentan aparte.
fn tomar_eventos() -> Vec<LoginWatchEvent> {
    let todos = EVENTOS.with(|e| std::mem::take(&mut *e.borrow_mut()));
    let (cierres, resto): (Vec<_>, Vec<_>) = todos
        .into_iter()
        .partition(|e| matches!(e, LoginWatchEvent::Left));
    CIERRES.with(|c| c.set(c.get() + cierres.len()));
    resto
}

fn resumen_y_salir() {
    println!("=== RESUMEN ===");
    let todo = RESULTADOS.with(|r| {
        let r = r.borrow();
        for (nombre, ok) in r.iter() {
            println!("{nombre}: {}", if *ok { "OK" } else { "FALLA" });
        }
        !r.is_empty() && r.iter().all(|(_, ok)| *ok)
    });
    println!("RESULTADO GLOBAL: {}", if todo { "OK" } else { "FALLA" });
    VIEW.with(|slot| slot.borrow_mut().take());
    std::process::exit(if todo { 0 } else { 1 });
}

// ---------------------------------------------------------------------------------------------
// Casos
// ---------------------------------------------------------------------------------------------

fn caso_inicio() {
    println!("--- caso 1: busqueda en la pagina de acceso");
    cdp(
        "Emulation.setFocusEmulationEnabled",
        "{\"enabled\":true}",
        || {},
    );
    con_vista(|view| {
        view.find_login_fields(|r| {
            let ok = matches!(&r, Ok(f) if f.has_password_field && !f.has_identifier_field
                && !f.has_one_time_code_field);
            marcar(
                "1a pagina con contrasena: sin identificador ni codigo",
                ok,
                &format!("{r:?}"),
            );
            vigilar();
            vigilar(); // idempotente: no debe duplicar avisos
            despues(8, caso_sinteticos);
        });
    });
}

fn caso_sinteticos() {
    println!("--- caso 2: eventos sinteticos de la pagina");
    en_pagina("window.__sintetico()", |_| {
        despues(4, || {
            let eventos = tomar_eventos();
            marcar(
                "2 eventos de la pagina (isTrusted=false) no producen avisos",
                eventos.is_empty(),
                &format!("{} avisos", eventos.len()),
            );
            en_pagina("window.__pedir()", |_| {
                despues(4, || {
                    let eventos = tomar_eventos();
                    marcar(
                        "2b requestSubmit() de la pagina sin gesto no produce avisos",
                        eventos.is_empty(),
                        &format!("{} avisos", eventos.len()),
                    );
                    caso_iframe();
                });
            });
        });
    });
}

fn caso_iframe() {
    println!("--- caso 3: iframe de otro origen");
    en_pagina(
        "(function(){var r=document.getElementById('ifr').getBoundingClientRect();\
         return Math.round(r.left+60)+','+Math.round(r.top+15)})()",
        |t| {
            let (x, y) = t.split_once(',').unwrap_or(("0", "0"));
            let (x, y): (i32, i32) = (x.parse().unwrap_or(0), y.parse().unwrap_or(0));
            clic(x, y, || {
                escribir("iframe-x", || {
                    enter(|| {
                        despues(6, || {
                            let eventos = tomar_eventos();
                            let informes = INFORMES.with(|i| i.borrow().clone());
                            let envios = informes
                                .and_then(|i| i.lock().ok().map(|l| l.clone()))
                                .unwrap_or_default();
                            marcar(
                                "3a el formulario del iframe SI recibio la interaccion",
                                envios.iter().any(|v| v == "iframe-x"),
                                &format!("{} envios", envios.len()),
                            );
                            marcar(
                                "3b el iframe no produce avisos",
                                eventos.is_empty(),
                                &format!("{} avisos", eventos.len()),
                            );
                            caso_foco();
                        });
                    });
                });
            });
        },
    );
}

fn caso_foco() {
    println!("--- caso 4: foco, envio por clic y por Enter");
    clic_en("u", || {
        despues(4, || {
            let eventos = tomar_eventos();
            let rect = match eventos.as_slice() {
                [
                    LoginWatchEvent::Focused {
                        origin,
                        kind: LoginFieldKind::Username,
                        rect,
                    },
                ] if *origin == origen_a() => Some(*rect),
                _ => None,
            };
            println!("  {} avisos tras el clic en el usuario", eventos.len());
            marcar(
                "4a clic en el usuario: un solo Focused(Username) con el origen del navegador",
                rect.is_some(),
                &format!("{eventos:?}"),
            );
            en_pagina(
                "(function(){var r=document.getElementById('u').getBoundingClientRect(),\
                 d=window.devicePixelRatio||1;return [r.left*d,r.top*d,r.width*d,r.height*d]\
                 .map(Math.round).join(',')})()",
                move |esperado| {
                    let partes: Vec<i32> =
                        esperado.split(',').filter_map(|p| p.parse().ok()).collect();
                    let ok = matches!((rect, partes.as_slice()), (Some((x, y, w, h)), [ex, ey, ew, eh])
                        if (x - ex).abs() <= 1 && (y - ey).abs() <= 1
                            && (w - ew).abs() <= 1 && (h - eh).abs() <= 1);
                    marcar(
                        "4b el rectangulo coincide con getBoundingClientRect por devicePixelRatio",
                        ok,
                        &format!("evento={rect:?} esperado={esperado}"),
                    );
                    caso_envio();
                },
            );
        });
    });
}

fn caso_envio() {
    escribir(USUARIO, || {
        clic_en("p", || {
            despues(4, || {
                CIERRES.with(|c| c.set(0));
                let eventos = tomar_eventos();
                marcar(
                    "4c0 escribir en el usuario cierra el panel una sola vez",
                    CIERRES.with(Cell::get) == 1,
                    &format!("{} cierres", CIERRES.with(Cell::get)),
                );
                marcar(
                    "4c clic en la contrasena: Focused(Password)",
                    matches!(
                        eventos.as_slice(),
                        [LoginWatchEvent::Focused {
                            kind: LoginFieldKind::Password,
                            ..
                        }]
                    ),
                    &format!("{eventos:?}"),
                );
                escribir(CLAVE, || {
                    clic_en("go", || {
                        despues(4, || {
                            let eventos = tomar_eventos();
                            let ok = matches!(eventos.as_slice(),
                                [LoginWatchEvent::Submitted(c)]
                                if c.origin() == origen_a() && c.username() == USUARIO
                                    && c.password() == CLAVE);
                            marcar(
                                "4d clic en Entrar: un solo Submitted con origen, usuario y clave",
                                ok,
                                &format!("{eventos:?}"),
                            );
                            // Pasa mas de 1,5 s: el guion descarta repetidos iguales antes.
                            despues(8, caso_enter);
                        });
                    });
                });
            });
        });
    });
}

fn caso_enter() {
    clic_en("p", || {
        enter(|| {
            despues(4, || {
                let eventos = tomar_eventos();
                let envios = eventos
                    .iter()
                    .filter(|e| {
                        matches!(e, LoginWatchEvent::Submitted(c)
                        if c.origin() == origen_a() && c.password() == CLAVE)
                    })
                    .count();
                marcar(
                    "4e Enter en la contrasena: un Submitted",
                    envios == 1,
                    &format!("{envios} envios, {} avisos", eventos.len()),
                );
                en_pagina("window.__pedir()", |_| {
                    despues(6, || {
                        let eventos = tomar_eventos();
                        marcar(
                            "4f requestSubmit() con el gesto ya gastado no produce avisos",
                            eventos.is_empty(),
                            &format!("{} avisos", eventos.len()),
                        );
                        caso_etiqueta();
                    });
                });
            });
        });
    });
}

/// Un clic en un boton que no envia (`preventDefault`) deja un gesto: sirve para un envio, no para
/// cincuenta. Y el clic en la etiqueta del campo no abre el panel.
fn caso_etiqueta() {
    en_pagina(
        "(function(){document.getElementById('go').addEventListener('click',function(e){\
         e.preventDefault();setTimeout(window.__pedir,300)},{once:true});return 'ok'})()",
        |_| {
            clic_en("go", || {
                despues(8, || {
                    let eventos = tomar_eventos();
                    marcar(
                        "4g un gesto vale para un solo envio",
                        matches!(eventos.as_slice(), [LoginWatchEvent::Submitted(_)]),
                        &format!("{} avisos", eventos.len()),
                    );
                    clic_en("l", || {
                        despues(4, || {
                            let eventos = tomar_eventos();
                            marcar(
                                "4h clic en la etiqueta del campo: no abre el panel",
                                eventos.is_empty(),
                                &format!("{eventos:?}"),
                            );
                            caso_enlace_oculto();
                        });
                    });
                });
            });
        },
    );
}

fn caso_enlace_oculto() {
    println!("--- caso 5: la pagina no ve el enlace ni el guion");
    en_pagina(
        "Object.getOwnPropertyNames(window).filter(function(n){return /^tn[0-9a-f]{32}$/.test(n)})\
         .length+'|'+typeof window.__tnVig+'|'+typeof window.__tnVigOff",
        |t| {
            marcar(
                "5 sin enlace aleatorio ni guion en el mundo de la pagina",
                t == "0|undefined|undefined",
                &t,
            );
            caso_dos_pasos();
        },
    );
}

fn caso_dos_pasos() {
    println!("--- caso 6: acceso en dos pasos");
    ir(&format!("{}/paso1.html", origen_a()), || {
        con_vista(|view| {
            view.find_login_fields(|r| {
                let ok = matches!(&r, Ok(f) if !f.has_password_field && f.has_identifier_field
                    && !f.has_one_time_code_field);
                marcar("6a pagina de paso 1: hay identificador, no contrasena", ok, &format!("{r:?}"));
                vigilar();
                despues(8, || {
                    clic_en("e", || {
                        escribir(USUARIO, || {
                            clic_en("go", || {
                                despues(4, || {
                                    let eventos = tomar_eventos();
                                    let ident = eventos.iter().any(|e| matches!(e,
                                        LoginWatchEvent::Identifier { origin, username }
                                        if *origin == origen_a() && username.as_str() == USUARIO));
                                    let envios = eventos
                                        .iter()
                                        .filter(|e| matches!(e, LoginWatchEvent::Submitted(_)))
                                        .count();
                                    marcar(
                                        "6b envio sin contrasena: Identifier con el origen del navegador",
                                        ident && envios == 0,
                                        &format!("{eventos:?}"),
                                    );
                                    caso_codigo();
                                });
                            });
                        });
                    });
                });
            });
        });
    });
}

fn caso_codigo() {
    println!("--- caso 7: campo de codigo de un solo uso");
    ir(&format!("{}/otp.html", origen_a()), || {
        con_vista(|view| {
            view.find_login_fields(|r| {
                let ok = matches!(&r, Ok(f) if f.has_one_time_code_field && !f.has_password_field);
                marcar("7a hay campo de codigo", ok, &format!("{r:?}"));
                vigilar();
                despues(8, || {
                    clic_en("c", || {
                        despues(4, || {
                            let eventos = tomar_eventos();
                            marcar(
                                "7b clic en el codigo: Focused(OneTimeCode)",
                                matches!(
                                    eventos.as_slice(),
                                    [LoginWatchEvent::Focused {
                                        kind: LoginFieldKind::OneTimeCode,
                                        ..
                                    }]
                                ),
                                &format!("{eventos:?}"),
                            );
                            caso_rellenar_codigo();
                        });
                    });
                });
            });
        });
    });
}

fn valor_codigo(hecho: impl FnOnce(String) + 'static) {
    en_pagina("document.getElementById('c').value", hecho);
}

fn caso_rellenar_codigo() {
    con_vista(|view| {
        let ajeno = format!("http://127.0.0.1:{PORT_B}");
        view.fill_one_time_code(&ajeno, "123456", |r| {
            let rechazado = r == Err(FillError::OriginMismatch);
            valor_codigo(move |v| {
                marcar(
                    "7c origen ajeno: OriginMismatch y nada escrito",
                    rechazado && v.is_empty(),
                    &format!("rechazado={rechazado} vacio={}", v.is_empty()),
                );
                con_vista(|view| {
                    view.fill_one_time_code(&origen_a(), "12 34", |r| {
                        marcar(
                            "7d codigo con caracteres no validos: rechazado",
                            r == Err(FillError::Engine("codigo")),
                            &format!("{r:?}"),
                        );
                        con_vista(|view| {
                            view.fill_one_time_code(&origen_a(), "123456", |r| {
                                let ok = r.is_ok();
                                valor_codigo(move |v| {
                                    marcar(
                                        "7e origen exacto: escribe el codigo",
                                        ok && v == "123456",
                                        &format!(
                                            "llamada ok={ok} valor correcto={}",
                                            v == "123456"
                                        ),
                                    );
                                    caso_navegar();
                                });
                            });
                        });
                    });
                });
            });
        });
    });
}

fn caso_navegar() {
    println!("--- caso 8: tras navegar no queda vigilante hasta pedirlo");
    ir(&format!("{}/otra.html", origen_a()), || {
        // Sin llamar a watch_logins: la pagina nueva no tiene guion.
        clic_en("u", || {
            escribir(USUARIO, || {
                clic_en("p", || {
                    escribir(CLAVE, || {
                        clic_en("go", || {
                            despues(5, || {
                                let eventos = tomar_eventos();
                                marcar(
                                    "8a pagina nueva sin vigilante: ningun aviso",
                                    eventos.is_empty(),
                                    &format!("{} avisos", eventos.len()),
                                );
                                vigilar();
                                despues(8, || {
                                    clic_en("u", || {
                                        despues(4, || {
                                            let eventos = tomar_eventos();
                                            marcar(
                                                "8b tras pedirlo de nuevo: un Focused",
                                                matches!(
                                                    eventos.as_slice(),
                                                    [LoginWatchEvent::Focused { .. }]
                                                ),
                                                &format!("{eventos:?}"),
                                            );
                                            caso_parar();
                                        });
                                    });
                                });
                            });
                        });
                    });
                });
            });
        });
    });
}

fn caso_parar() {
    println!("--- caso 9: stop_watching_logins");
    con_vista(WebView::stop_watching_logins);
    despues(4, || {
        clic_en("p", || {
            enter(|| {
                despues(5, || {
                    let eventos = tomar_eventos();
                    marcar(
                        "9 tras parar: ningun aviso",
                        eventos.is_empty(),
                        &format!("{} avisos", eventos.len()),
                    );
                    resumen_y_salir();
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Ventana y bucle
// ---------------------------------------------------------------------------------------------

fn ajustar(hwnd: HWND) {
    let mut rect = RECT::default();
    // SAFETY: `hwnd` es la ventana de este hilo y `rect` es un local vivo.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_err() {
        return;
    }
    VIEW.with(|view| {
        if let Some(view) = view.borrow().as_ref() {
            let _ = view.set_bounds(0, 0, rect.right - rect.left, rect.bottom - rect.top);
        }
    });
}

fn al_tick() {
    let tick = TICK.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    if tick >= LIMITE_TICKS {
        println!("!!! tiempo limite de 150 s agotado");
        marcar("limite de tiempo", false, "se agoto el tiempo");
        resumen_y_salir();
    }
    let listas: Vec<Accion> = PENDIENTES.with(|p| {
        let mut p = p.borrow_mut();
        let (vencidas, resto): (Vec<_>, Vec<_>) = p.drain(..).partition(|(en, _)| tick >= *en);
        *p = resto;
        vencidas.into_iter().map(|(_, a)| a).collect()
    });
    for accion in listas {
        accion();
    }
    // Espera 1,5 s tras DOMContentLoaded para que el iframe cargue.
    if let Some(listo) = DOM_LISTO_EN.with(Cell::get)
        && tick >= listo + 6
        && !INICIADO.with(Cell::get)
    {
        INICIADO.with(|i| i.set(true));
        caso_inicio();
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            ajustar(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            al_tick();
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos tal cual de la cola de mensajes.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;
    let informes: Informes = Arc::new(Mutex::new(Vec::new()));
    INFORMES.with(|i| *i.borrow_mut() = Some(informes.clone()));
    servir(PORT_A, informes.clone())?;
    servir(PORT_B, informes)?;

    // SAFETY: sin precondiciones; devuelve el modulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewG12"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estaticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase de ventana".into());
    }
    // SAFETY: la clase quedo registrada; los demas argumentos son valores validos. Ventana de
    // herramientas sin activacion, fuera de la pantalla.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnWebviewG12"),
            w!("tn-webview g12"),
            WS_OVERLAPPEDWINDOW,
            -32_000,
            100,
            1000,
            700,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `hwnd` es la ventana recien creada en este hilo; no activa.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, TICK_MS, None);
    }

    std::fs::create_dir_all(DATA_DIR)?;
    let environment = Environment::create(Path::new(DATA_DIR))?;
    println!(
        "runtime de WebView2: {}",
        environment.browser_version().unwrap_or_default()
    );
    environment.create_webview(hwnd, None, move |result| {
        let view = match result {
            Ok(view) => view,
            Err(err) => {
                println!("error al crear la vista: {err}");
                return;
            }
        };
        view.set_event_handler(|event| {
            if matches!(event, WebViewEvent::DomReady) && DOM_LISTO_EN.with(Cell::get).is_none() {
                DOM_LISTO_EN.with(|d| d.set(Some(TICK.with(Cell::get))));
            }
        });
        if let Err(err) = view.navigate(&format!("http://127.0.0.1:{PORT_A}/login.html")) {
            println!("error al navegar: {err}");
        }
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
        ajustar(hwnd);
    })?;

    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estandar en el hilo que creo la ventana.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        // SAFETY: `msg` fue llenado por `GetMessageW`.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}
