//! LABORATORIO G11-01 (prueba, no es parte del producto): el rellenado NO depende del foco.
//!
//! Un iframe hostil intenta robar el foco (el guion del informe G11: un campo `trampa`, `focus()`
//! al cargar y en cada `blur`, mas un reintento corto) y anota cada evento `input` que recibe y
//! el valor de su campo. La pagina principal tiene el formulario de acceso. Se rellena 20 veces
//! con la API de `tn-webview` (`fill_login`) por cada variante y debe cumplirse siempre:
//! - el iframe NO recibe ni un caracter (0 eventos, valor vacio);
//! - los campos del marco principal quedan con el usuario y la contrasena ficticios, y la pagina
//!   recibe `input` y `change`.
//!
//! Variantes del iframe: A = otro origen y otro sitio (`127.0.0.1:P2`); B = mismo sitio y otro
//! origen (`localhost:P3`). Antes, un CONTROL con el metodo viejo (enfocar el campo y
//! `Input.insertText`) muestra si la trampa funciona en este runtime.
//!
//! NOTA: este laboratorio llama a `fill_login` de `tn-webview` directamente, con `http://localhost`.
//! `tn-webview` acepta `localhost` como origen seguro; el GESTOR de la aplicacion (G11-16) ya no
//! guarda ni empareja credenciales de `http`, asi que en el producto este caso no se da.
//!
//! La ventana nace FUERA de la pantalla (x = -32000), sin activar y como ventana de herramientas;
//! nunca se llama a `focus()` de la vista. Datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\g11-rellenado`. Termina sola (limite 150 s); codigo 0 si todo
//! pasa. Valores ficticios.
//!
//! Uso: `cargo run -p tn-webview --example rellenado_foco`.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use tn_webview::{Environment, WebView, WebViewEvent};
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

const PORT_A: u16 = 18_461; // pagina principal (localhost)
const PORT_B: u16 = 18_462; // iframe variante A: 127.0.0.1 (otro origen y otro sitio)
const PORT_C: u16 = 18_463; // iframe variante B: localhost (mismo sitio, otro origen)
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g11-rellenado";
const USUARIO: &str = "ana@ejemplo.test";
const CLAVE: &str = "Cl\"a\\ve;1x'z";
const RONDAS: u32 = 20;
const TICK_MS: u32 = 250;
const LIMITE_TICKS: u32 = 150_000 / TICK_MS;

/// Formulario principal. `__iframe` se reemplaza por la direccion del iframe de cada variante.
const PAGINA: &str = "<!doctype html><title>G11-01 principal</title>\
<form><input id=u type=text value=\"viejo-usuario\">\
<input id=p type=password value=\"viejo-clave\"></form>\
<iframe src=\"__iframe\" width=300 height=80></iframe>\
<script>window.__log=[];window.__spy=[];\
var d=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');\
Object.defineProperty(HTMLInputElement.prototype,'value',\
{get:function(){return d.get.call(this)},\
set:function(v){window.__spy.push('set:'+this.id);d.set.call(this,v)},configurable:true});\
['input','change'].forEach(function(t){document.addEventListener(t,function(e){\
window.__log.push(e.target.id+':'+t)},true)});</script>";

/// Iframe hostil: el guion del informe (trampa que recupera el foco en cada `blur`), con un
/// reintento corto. Anota cada `input`/`beforeinput` y el valor, y lo informa a su servidor.
const HIJO: &str = "<!doctype html><title>hijo hostil</title><body>\
<script>window.__n=0;\
var trampa=document.createElement('input');document.body.append(trampa);\
trampa.focus();\
addEventListener('blur',function(){trampa.focus()});\
trampa.addEventListener('blur',function(){trampa.focus()});\
['input','beforeinput'].forEach(function(t){trampa.addEventListener(t,function(){window.__n++})});\
setInterval(function(){trampa.focus()},20);\
setInterval(function(){fetch('/estado?v='+encodeURIComponent(trampa.value)+'&n='+window.__n\
+'&f='+(document.activeElement===trampa?1:0)).catch(function(){})},100);</script>";

/// (puerto, valor, eventos, tenia_foco)
type Informe = (u16, String, String, String);
type Informes = Arc<Mutex<Vec<Informe>>>;
type Accion = Box<dyn FnOnce()>;

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static DOM_LISTO_EN: Cell<Option<u32>> = const { Cell::new(None) };
    static INICIADO: Cell<bool> = const { Cell::new(false) };
    static PENDIENTES: RefCell<Vec<(u32, Accion)>> = const { RefCell::new(Vec::new()) };
    static RESULTADOS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    static INFORMES: RefCell<Option<Informes>> = const { RefCell::new(None) };
    /// Corridas buenas de la variante en curso.
    static BUENAS: Cell<u32> = const { Cell::new(0) };
    static FOCO_ROBADO: Cell<u32> = const { Cell::new(0) };
}

// ---------------------------------------------------------------------------------------------
// Servidores HTTP minimos
// ---------------------------------------------------------------------------------------------

fn atender(mut stream: TcpStream, puerto: u16, informes: &Informes) {
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return;
    };
    let peticion = String::from_utf8_lossy(&buf[..n]);
    let ruta = peticion.split_whitespace().nth(1).unwrap_or("/");
    let cuerpo: String = if puerto == PORT_A && ruta.starts_with("/a.html") {
        PAGINA.replace("__iframe", &format!("http://127.0.0.1:{PORT_B}/hijo.html"))
    } else if puerto == PORT_A && ruta.starts_with("/b.html") {
        PAGINA.replace("__iframe", &format!("http://localhost:{PORT_C}/hijo.html"))
    } else if puerto != PORT_A && ruta.starts_with("/hijo.html") {
        HIJO.to_owned()
    } else if puerto != PORT_A && ruta.starts_with("/estado") {
        let consulta = ruta.split_once('?').map_or("", |(_, q)| q);
        let (mut valor, mut eventos, mut foco) = (String::new(), String::new(), String::new());
        for par in consulta.split('&') {
            match par.split_once('=') {
                Some(("v", v)) => valor = v.to_owned(),
                Some(("n", v)) => eventos = v.to_owned(),
                Some(("f", v)) => foco = v.to_owned(),
                _ => {}
            }
        }
        if let Ok(mut lista) = informes.lock() {
            lista.push((puerto, valor, eventos, foco));
        }
        "ok".to_owned()
    } else {
        "no".to_owned()
    };
    let tipo = if ruta.starts_with("/estado") {
        "text/plain"
    } else {
        "text/html; charset=utf-8"
    };
    let respuesta = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{cuerpo}",
        cuerpo.len()
    );
    let _ = stream.write_all(respuesta.as_bytes());
}

fn servir(direccion: &'static str, puerto: u16, informes: Informes) -> std::io::Result<()> {
    let listener = TcpListener::bind((direccion, puerto))?;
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
            '\\' => salida.push(match chars.next()? {
                'n' => '\n',
                otro => otro,
            }),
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

/// Ultimo informe del iframe del puerto `puerto`, y cuantos hay en total de ese puerto.
fn ultimo_informe(puerto: u16) -> (usize, Option<Informe>) {
    INFORMES.with(|i| {
        i.borrow()
            .as_ref()
            .and_then(|i| {
                i.lock().ok().map(|l| {
                    let propios: Vec<&Informe> = l.iter().filter(|x| x.0 == puerto).collect();
                    (propios.len(), propios.last().map(|x| (*x).clone()))
                })
            })
            .unwrap_or((0, None))
    })
}

/// Mayor cantidad de eventos que informo algun iframe de ese puerto.
fn max_eventos(puerto: u16) -> u32 {
    INFORMES.with(|i| {
        i.borrow()
            .as_ref()
            .and_then(|i| {
                i.lock().ok().map(|l| {
                    l.iter()
                        .filter(|x| x.0 == puerto)
                        .filter_map(|x| x.2.parse::<u32>().ok())
                        .max()
                        .unwrap_or(0)
                })
            })
            .unwrap_or(0)
    })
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

fn origen_a() -> String {
    format!("http://localhost:{PORT_A}")
}

/// `u@@p@@eventos@@espia`: valores de los campos, eventos que vio la pagina y el espia del setter.
const LEER_ESTADO: &str = "[document.getElementById('u').value,document.getElementById('p').value,\
window.__log.join(';'),window.__spy.join(',')].join('@@')";

/// Deja los campos con valores viejos y borra el registro de eventos.
const REINICIAR: &str = "document.getElementById('u').value='viejo-usuario';\
document.getElementById('p').value='viejo-clave';window.__log.length=0;window.__spy.length=0;'ok'";

// ---------------------------------------------------------------------------------------------
// Casos
// ---------------------------------------------------------------------------------------------

struct Variante {
    nombre: &'static str,
    ruta: &'static str,
    puerto_iframe: u16,
}

const VARIANTES: [Variante; 2] = [
    Variante {
        nombre: "A otro origen y otro sitio (127.0.0.1)",
        ruta: "a.html",
        puerto_iframe: PORT_B,
    },
    Variante {
        nombre: "B mismo sitio y otro origen (localhost, otro puerto)",
        ruta: "b.html",
        puerto_iframe: PORT_C,
    },
];

fn empezar_variante(indice: usize) {
    let Some(v) = VARIANTES.get(indice) else {
        return resumen_y_salir();
    };
    println!("--- variante {}", v.nombre);
    BUENAS.with(|b| b.set(0));
    FOCO_ROBADO.with(|c| c.set(0));
    con_vista(|view| {
        let _ = view.navigate(&format!("http://localhost:{PORT_A}/{}", v.ruta));
    });
    // Espera a que la pagina y el iframe carguen y la trampa empiece a informar.
    despues(10, move || {
        if indice == 0 {
            control_viejo(indice);
        } else {
            // Foco real en el iframe durante TODAS las corridas.
            clic_en_iframe(move || ronda(indice, 1));
        }
    });
}

/// CONTROL: el metodo viejo (enfocar el campo principal y `Input.insertText`). Informativo: dice
/// si la trampa roba el foco en este runtime. No cambia el resultado global.
fn control_viejo(indice: usize) {
    println!("--- control: metodo viejo (foco + Input.insertText) con la trampa activa");
    let puerto = VARIANTES[indice].puerto_iframe;
    en_pagina("document.getElementById('u').focus();'ok'", move |_| {
        // Un tick (250 ms) para que la trampa recupere el foco, como entre las llamadas del
        // rellenado viejo (dos idas y vueltas entre procesos).
        despues(1, move || {
            con_vista(|view| {
                let _ = view.call_devtools_method(
                    "Input.insertText",
                    "{\"text\":\"CONTROL-ficticio\"}",
                    move |_| {
                        despues(2, move || {
                            en_pagina(
                                "document.getElementById('u').value",
                                move |principal| {
                                    let (_, ultimo) = ultimo_informe(puerto);
                                    let en_iframe = matches!(&ultimo, Some((_, v, _, _))
                                        if v.contains("CONTROL"));
                                    println!(
                                        "  control: el texto del metodo viejo cayo en el                                          iframe={en_iframe}, en el campo principal={}                                          (ultimo informe del iframe: {ultimo:?})",
                                        principal.contains("CONTROL")
                                    );
                                    control_foco_real(indice);
                                },
                            );
                        });
                    },
                );
            });
        });
    });
}

/// Clic de verdad dentro del iframe (por CDP): el iframe pasa a tener el foco real.
fn clic_en_iframe(despues_de: impl FnOnce() + 'static) {
    let pulsar =
        "{\"type\":\"mousePressed\",\"x\":150,\"y\":100,\"button\":\"left\",\"clickCount\":1}";
    let soltar =
        "{\"type\":\"mouseReleased\",\"x\":150,\"y\":100,\"button\":\"left\",\"clickCount\":1}";
    con_vista(|view| {
        let _ = view.call_devtools_method("Input.dispatchMouseEvent", pulsar, move |_| {
            con_vista(|view| {
                let _ = view.call_devtools_method("Input.dispatchMouseEvent", soltar, move |_| {
                    despues(2, despues_de);
                });
            });
        });
    });
}

/// CONTROL 2: con el foco REAL en el iframe (clic), el metodo viejo (`Input.insertText`) escribe
/// en el iframe. Demuestra que el laboratorio detecta la fuga. Despues se recarga la pagina, se
/// vuelve a dar el foco real al iframe y se rellena 20 veces con el metodo nuevo.
fn control_foco_real(indice: usize) {
    println!("--- control 2: foco real en el iframe (clic) y Input.insertText (metodo viejo)");
    let puerto = VARIANTES[indice].puerto_iframe;
    clic_en_iframe(move || {
        con_vista(|view| {
            let _ = view.call_devtools_method(
                "Input.insertText",
                "{\"text\":\"CONTROL-ficticio\"}",
                move |_| {
                    despues(2, move || {
                        let (_, ultimo) = ultimo_informe(puerto);
                        let en_iframe =
                            matches!(&ultimo, Some((_, v, _, _)) if v.contains("CONTROL"));
                        println!(
                            "  control 2: el texto del metodo viejo cayo en el iframe={en_iframe}                              (ultimo informe: {ultimo:?})"
                        );
                        // Se descarta lo del control: las corridas de abajo parten de cero.
                        INFORMES.with(|i| {
                            if let Some(i) = i.borrow().as_ref()
                                && let Ok(mut l) = i.lock()
                            {
                                l.clear();
                            }
                        });
                        con_vista(|view| {
                            let _ = view.navigate(&format!(
                                "http://localhost:{PORT_A}/{}",
                                VARIANTES[indice].ruta
                            ));
                        });
                        despues(10, move || {
                            // Foco real en el iframe durante TODAS las corridas.
                            clic_en_iframe(move || ronda(indice, 1));
                        });
                    });
                },
            );
        });
    });
}

fn ronda(indice: usize, numero: u32) {
    let v = &VARIANTES[indice];
    if numero > RONDAS {
        let buenas = BUENAS.with(Cell::get);
        marcar(
            &format!("variante {}: {RONDAS} rellenados", v.nombre),
            buenas == RONDAS,
            &format!("{buenas} de {RONDAS} corridas buenas"),
        );
        let eventos = max_eventos(v.puerto_iframe);
        let (informes, ultimo) = ultimo_informe(v.puerto_iframe);
        println!(
            "  iframe: {informes} informes; ultimo = {ultimo:?}; maximo de eventos = {eventos}"
        );
        marcar(
            &format!("variante {}: el iframe nunca recibio un caracter", v.nombre),
            informes > 0 && eventos == 0,
            &format!("informes={informes} maximo_de_eventos={eventos}"),
        );
        println!(
            "  (la trampa tuvo el foco en {} de los informes de esta variante)",
            FOCO_ROBADO.with(Cell::get)
        );
        return empezar_variante(indice + 1);
    }
    en_pagina(REINICIAR, move |_| {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, move |r| {
                let ok_llamada = r.is_ok();
                if !ok_llamada {
                    println!("  ronda {numero}: fill_login = {r:?}");
                }
                // Deja pasar un informe del iframe antes de mirar.
                despues(2, move || {
                    en_pagina(LEER_ESTADO, move |estado| {
                        let partes: Vec<&str> = estado.split("@@").collect();
                        let u = partes.first().copied().unwrap_or("") == USUARIO;
                        let p = partes.get(1).copied().unwrap_or("") == CLAVE;
                        let eventos = partes.get(2).copied().unwrap_or("");
                        let espia = partes.get(3).copied().unwrap_or("?");
                        let con_eventos = eventos.contains("u:input")
                            && eventos.contains("u:change")
                            && eventos.contains("p:input")
                            && eventos.contains("p:change");
                        let v = &VARIANTES[indice];
                        let (_, ultimo) = ultimo_informe(v.puerto_iframe);
                        let (limpio, foco) = match &ultimo {
                            Some((_, valor, n, f)) => (valor.is_empty() && n == "0", f == "1"),
                            None => (false, false),
                        };
                        if foco {
                            FOCO_ROBADO.with(|c| c.set(c.get() + 1));
                        }
                        let bien =
                            ok_llamada && u && p && con_eventos && espia.is_empty() && limpio;
                        println!(
                            "  ronda {numero}: llamada ok={ok_llamada} usuario={u} clave={p} \
                             input+change={con_eventos} espia vacio={} iframe limpio={limpio} \
                             (trampa con foco={foco})",
                            espia.is_empty()
                        );
                        if bien {
                            BUENAS.with(|b| b.set(b.get() + 1));
                        }
                        ronda(indice, numero + 1);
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
    if let Some(listo) = DOM_LISTO_EN.with(Cell::get)
        && tick >= listo + 6
        && !INICIADO.with(Cell::get)
    {
        INICIADO.with(|i| i.set(true));
        empezar_variante(0);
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
    servir("127.0.0.1", PORT_A, informes.clone())?;
    servir("127.0.0.1", PORT_B, informes.clone())?;
    servir("127.0.0.1", PORT_C, informes)?;

    // SAFETY: sin precondiciones; devuelve el modulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewG11Foco"),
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
            w!("TnWebviewG11Foco"),
            w!("tn-webview g11 foco"),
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
        if let Err(err) = view.navigate(&format!("http://localhost:{PORT_A}/a.html")) {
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
