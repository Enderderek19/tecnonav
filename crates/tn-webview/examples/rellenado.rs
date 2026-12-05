//! LABORATORIO G8b (prueba, no es parte del producto): rellenado seguro y lectura por gesto
//! con los metodos de `WebView` (`find_login_fields`, `fill_login`, `read_login_for_save`).
//!
//! Casos, contra paginas locales en `127.0.0.1` (valores ficticios):
//! 1. Busqueda: campos visibles detectados; los ocultos de seis maneras se ignoran.
//! 2. Una segunda operacion simultanea devuelve `Busy`.
//! 3. Otro puerto como origen esperado: `OriginMismatch` y NO se escribe nada.
//! 4. Origen exacto: rellena (reemplaza lo previo), la pagina recibe `input` y `change` con
//!    `isTrusted=false` (desde G11-01 se escribe sobre el campo exacto desde el mundo aislado,
//!    sin foco), el espia del setter de `value` de la pagina no ve nada, los campos ocultos
//!    quedan vacios y el iframe de otro origen no recibe nada.
//! 5. `read_login_for_save` devuelve lo escrito y su `Debug` no muestra contenido.
//! 6. Pagina con solo campos ocultos: `has_password_field=false` y `fill_login` da `NoFields`.
//!
//! La ventana nace FUERA de la pantalla (x = -32000), sin activar y como ventana de
//! herramientas; nunca se llama a `focus()` de la vista. Datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\g8b`. Termina sola (limite 90 s); codigo 0 si todo pasa.
//!
//! Uso: `cargo run -p tn-webview --example rellenado`.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use tn_webview::{CapturedLogin, Environment, FillError, LoginForm, WebView, WebViewEvent};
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

const PORT_A: u16 = 18_451; // pagina principal
const PORT_B: u16 = 18_452; // iframe: otro origen
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g8b";
/// Valores ficticios: nunca una contrasena real. La clave lleva comillas y barra a proposito.
const USUARIO: &str = "ana@ejemplo.test";
const CLAVE: &str = "Cl\"a\\ve;1x'z";
const TICK_MS: u32 = 250;
const LIMITE_TICKS: u32 = 90_000 / TICK_MS;

/// Pagina principal. Antes del formulario hay campos de contrasena ocultos de seis maneras;
/// dentro, un campo de usuario oculto entre el usuario y la contrasena (senuelo). La pagina
/// espia el setter de `value` y registra los eventos de entrada.
const PAGINA_A: &str = "<!doctype html><title>G8b prueba</title>\
<input id=h1 type=password style=\"display:none\">\
<input id=h2 type=password style=\"visibility:hidden\">\
<input id=h3 type=password style=\"opacity:0\">\
<input id=h4 type=password style=\"position:absolute;left:-9999px\">\
<div aria-hidden=true><input id=h5 type=password></div>\
<input id=h6 type=password style=\"width:2px;height:2px;padding:0;border:0\">\
<form><input id=u type=text value=\"viejo-usuario\">\
<input id=ux type=text style=\"display:none\">\
<input id=p type=password value=\"viejo-clave\"></form>\
<iframe src=\"http://127.0.0.1:18452/hijo.html\" width=300 height=80></iframe>\
<script>\
window.secreto='x';window.__log=[];window.__spy=[];\
var d=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');\
Object.defineProperty(HTMLInputElement.prototype,'value',\
{get:function(){return d.get.call(this)},\
set:function(v){window.__spy.push('set:'+this.id);d.set.call(this,v)},configurable:true});\
['beforeinput','input','change'].forEach(function(t){document.addEventListener(t,function(e){\
window.__log.push(e.target.id+':'+e.type+':'+e.isTrusted+':'+(e.inputType||'-'))},true)});\
</script>";

/// Pagina con solo campos de contrasena que no se ven.
const PAGINA_OCULTA: &str = "<!doctype html><title>G8b oculta</title>\
<input id=h1 type=password style=\"display:none\">\
<input id=h2 type=password style=\"visibility:hidden\">\
<input id=h3 type=password style=\"opacity:0\">\
<div aria-hidden=true><input id=h5 type=password></div>";

/// Iframe de otro origen: informa su valor y sus eventos `input` al servidor cada 400 ms.
const PAGINA_B: &str = "<!doctype html><title>hijo</title><input id=q type=password>\
<script>window.__n=0;var q=document.getElementById('q');\
q.addEventListener('input',function(){window.__n++});\
setInterval(function(){fetch('/estado?v='+encodeURIComponent(q.value)+'&n='+window.__n)\
.catch(function(){})},400);</script>";

type Informes = Arc<Mutex<Vec<(String, String)>>>;
type Accion = Box<dyn FnOnce()>;

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static DOM_LISTO_EN: Cell<Option<u32>> = const { Cell::new(None) };
    static INICIADO: Cell<bool> = const { Cell::new(false) };
    static PENDIENTES: RefCell<Vec<(u32, Accion)>> = const { RefCell::new(Vec::new()) };
    static RESULTADOS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    static INFORMES: RefCell<Option<Informes>> = const { RefCell::new(None) };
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
    let (tipo, cuerpo): (&str, String) = if puerto == PORT_A && ruta.starts_with("/pagina.html") {
        ("text/html; charset=utf-8", PAGINA_A.to_owned())
    } else if puerto == PORT_A && ruta.starts_with("/oculta.html") {
        ("text/html; charset=utf-8", PAGINA_OCULTA.to_owned())
    } else if puerto == PORT_B && ruta.starts_with("/hijo.html") {
        ("text/html; charset=utf-8", PAGINA_B.to_owned())
    } else if puerto == PORT_B && ruta.starts_with("/estado") {
        let consulta = ruta.split_once('?').map_or("", |(_, q)| q);
        let (mut valor, mut eventos) = (String::new(), String::new());
        for par in consulta.split('&') {
            match par.split_once('=') {
                Some(("v", v)) => valor = v.to_owned(),
                Some(("n", v)) => eventos = v.to_owned(),
                _ => {}
            }
        }
        if let Ok(mut lista) = informes.lock() {
            lista.push((valor, eventos));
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

/// Evalua `expresion` en el mundo de la PAGINA (como la veria la pagina) y entrega el texto.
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

/// Estado de la pagina A: `u@@p@@ocultos (h1..h6 concatenados)@@eventos@@espia@@activo`.
const LEER_ESTADO: &str = "[document.getElementById('u').value,document.getElementById('p').value,\
['h1','h2','h3','h4','h5','h6'].map(function(i){return document.getElementById(i).value}).join(''),\
window.__log.join(';'),window.__spy.join(','),\
document.activeElement?document.activeElement.id:'-'].join('@@')";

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

fn origen_a() -> String {
    format!("http://127.0.0.1:{PORT_A}")
}

/// Casos 1 y 2: busqueda y operacion simultanea.
fn caso_busqueda() {
    println!("--- caso 1: find_login_fields");
    con_vista(|view| {
        view.find_login_fields(|r| {
            println!("  resultado: {r:?}");
            let ok = matches!(&r, Ok(LoginForm { origin, secure: true, has_password_field: true,
                has_username_field: true, password_field_count: 1, .. }) if *origin == origen_a());
            marcar(
                "1 busqueda (un solo campo visible, usuario asociado, origen seguro)",
                ok,
                &format!("{r:?}"),
            );
            caso_libre();
        });
        // Segunda llamada inmediata: la primera sigue en curso.
        view.find_login_fields(|r| {
            marcar(
                "2 operacion simultanea devuelve Busy",
                r == Err(FillError::Busy),
                &format!("{r:?}"),
            );
        });
    });
}

fn caso_libre() {
    // Tras terminar la primera, la vista queda libre: una nueva busqueda funciona.
    con_vista(|view| {
        view.find_login_fields(|r| {
            marcar("2b vista libre tras terminar", r.is_ok(), &format!("{r:?}"));
            caso_otro_origen();
        });
    });
}

/// Caso 3: otro puerto como origen esperado.
fn caso_otro_origen() {
    println!("--- caso 3: fill_login con origen esperado de otro puerto");
    let otro = format!("http://127.0.0.1:{PORT_B}");
    con_vista(|view| {
        view.fill_login(&otro, USUARIO, CLAVE, |r| {
            let rechazado = r == Err(FillError::OriginMismatch);
            en_pagina(LEER_ESTADO, move |estado| {
                let partes: Vec<&str> = estado.split("@@").collect();
                let intacto = partes.first() == Some(&"viejo-usuario")
                    && partes.get(1) == Some(&"viejo-clave")
                    && partes.get(3) == Some(&"");
                marcar(
                    "3 otro puerto: OriginMismatch y nada escrito",
                    rechazado && intacto,
                    &format!("rechazado={rechazado} campos intactos y sin eventos={intacto}"),
                );
                caso_relleno();
            });
        });
    });
}

/// Caso 4: origen exacto.
fn caso_relleno() {
    println!("--- caso 4: fill_login con el origen exacto");
    con_vista(|view| {
        view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
            println!("  resultado: {r:?}");
            let ok_llamada = r.is_ok();
            en_pagina(LEER_ESTADO, move |estado| {
                let partes: Vec<&str> = estado.split("@@").collect();
                let usuario = partes.first().copied().unwrap_or("");
                let clave = partes.get(1).copied().unwrap_or("");
                let ocultos = partes.get(2).copied().unwrap_or("?");
                let eventos = partes.get(3).copied().unwrap_or("");
                let espia = partes.get(4).copied().unwrap_or("?");
                let activo = partes.get(5).copied().unwrap_or("");
                println!(
                    "  usuario correcto={} clave correcta={} (sin mostrar valores) \
                     ocultos vacios={} activo={activo}",
                    usuario == USUARIO,
                    clave == CLAVE,
                    ocultos.is_empty()
                );
                println!("  eventos de la pagina: [{eventos}]");
                println!("  espia del setter de value: [{espia}]");
                marcar(
                    "4a rellena usuario y clave (reemplaza lo previo)",
                    ok_llamada && usuario == USUARIO && clave == CLAVE,
                    &format!("llamada ok={ok_llamada}"),
                );
                marcar(
                    "4b la pagina recibio input y change (isTrusted=false, escritura sin foco)",
                    eventos.contains("u:input:false")
                        && eventos.contains("u:change:false")
                        && eventos.contains("p:input:false")
                        && eventos.contains("p:change:false"),
                    eventos,
                );
                marcar(
                    "4c el espia del setter de value no vio nada",
                    espia.is_empty(),
                    espia,
                );
                marcar(
                    "4d campos ocultos sin rellenar",
                    ocultos.is_empty(),
                    &format!("vacios={}", ocultos.is_empty()),
                );
                caso_lectura();
            });
        });
    });
}

/// Caso 5: lectura para guardar.
fn caso_lectura() {
    println!("--- caso 5: read_login_for_save");
    con_vista(|view| {
        view.read_login_for_save(|r: Result<CapturedLogin, FillError>| {
            let ok = matches!(&r, Ok(c) if c.origin() == origen_a() && c.username() == USUARIO
                && c.password() == CLAVE);
            let mostrado = format!("{r:?}");
            let oculto = !mostrado.contains("Cl") && !mostrado.contains("ana@");
            println!("  Debug del resultado: {mostrado}");
            marcar(
                "5a devuelve lo escrito y el origen exacto",
                ok,
                "valores comparados",
            );
            marcar("5b Debug sin contenido", oculto, &mostrado);
            caso_iframe();
        });
    });
}

/// Espera a que el iframe informe y comprueba que no recibio nada.
fn caso_iframe() {
    despues(6, || {
        let informes = INFORMES.with(|i| i.borrow().clone());
        let (total, ultimo) = informes
            .as_ref()
            .and_then(|i| i.lock().ok().map(|l| (l.len(), l.last().cloned())))
            .unwrap_or((0, None));
        println!("--- caso 4e: iframe de otro origen: {total} informes; ultimo = {ultimo:?}");
        let vacio = matches!(&ultimo, Some((v, n)) if v.is_empty() && n == "0");
        marcar(
            "4e el iframe de otro origen no recibio nada",
            total > 0 && vacio,
            &format!("{ultimo:?}"),
        );
        caso_oculta();
    });
}

/// Caso 6: pagina con solo campos ocultos.
fn caso_oculta() {
    println!("--- caso 6: pagina con solo campos de contrasena ocultos");
    con_vista(|view| {
        let _ = view.navigate(&format!("http://127.0.0.1:{PORT_A}/oculta.html"));
    });
    despues(12, || {
        con_vista(|view| {
            view.find_login_fields(|r| {
                let ok =
                    matches!(&r, Ok(f) if !f.has_password_field && f.password_field_count == 0);
                marcar("6a busqueda sin campos visibles", ok, &format!("{r:?}"));
                con_vista(|view| {
                    view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                        marcar(
                            "6b fill_login da NoFields",
                            r == Err(FillError::NoFields),
                            &format!("{r:?}"),
                        );
                        en_pagina(
                            "['h1','h2','h3','h5'].map(function(i){return \
                             document.getElementById(i).value}).join('')",
                            |ocultos| {
                                marcar(
                                    "6c ningun campo oculto recibio texto",
                                    ocultos.is_empty(),
                                    "valores vacios",
                                );
                                resumen_y_salir();
                            },
                        );
                    });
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
        println!("!!! tiempo limite de 90 s agotado");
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
    // Espera 1,5 s tras DOMContentLoaded para que el iframe cargue y arranque su informe.
    if let Some(listo) = DOM_LISTO_EN.with(Cell::get)
        && tick >= listo + 6
        && !INICIADO.with(Cell::get)
    {
        INICIADO.with(|i| i.set(true));
        caso_busqueda();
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
        lpszClassName: w!("TnWebviewG8b"),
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
            w!("TnWebviewG8b"),
            w!("tn-webview g8b"),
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
        if let Err(err) = view.navigate(&format!("http://127.0.0.1:{PORT_A}/pagina.html")) {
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
