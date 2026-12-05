//! LABORATORIO G11, segunda pasada (prueba, no es parte del producto): paginas que intentan
//! llevar el secreto del rellenado a otro lugar, o que cambian entre la deteccion y la escritura.
//!
//! Casos, contra paginas locales (valores ficticios):
//! 1. Marco principal con formulario, un iframe DEL MISMO ORIGEN con su propio formulario y un
//!    campo de contrasena en una raiz de sombra abierta: solo se rellena el marco principal.
//! 2. Sin campo en el marco principal (solo en el iframe del mismo origen y en la sombra):
//!    `NoFields` y nada escrito.
//! 3. Al recibir `input` del usuario, la pagina MUEVE el campo de contrasena a un iframe del
//!    mismo origen: la escritura de la contrasena se rechaza.
//! 4. Al recibir `input` del usuario, la pagina cambia el `type` del campo a `text`, o lo mete en
//!    una raiz de sombra cerrada: se anota lo que pasa (sigue siendo la misma pagina).
//! 5. Al recibir `input` del usuario, la pagina navega a OTRO SITIO que tiene un campo de
//!    contrasena con `autofocus` (enseguida, y con retrasos de 0 a 16 ms): el otro sitio no
//!    recibe nada.
//! 6. Carreras de navegacion: `fill_login` y `navigate` a otro sitio lanzados juntos, en los dos
//!    ordenes, varias rondas: el otro sitio nunca recibe nada.
//! 7. Campos que la persona no ve (tapados, recortados, dentro de un contenedor de alto cero,
//!    casi transparentes): la deteccion debe rechazarlos todos (G11B-07).
//! 8. Nombres del DOM que pisan `document.querySelectorAll` y `form.elements`: no desvian el
//!    rellenado (el mundo aislado no ve los nombres del documento de la pagina).
//! 10. `post_json` a una vista suspendida: se anota si el mensaje llega al volver a la vista (asi
//!     viaja el aviso de bloqueo a la pagina de contrasenas).
//! 11. Documento servido con `Content-Security-Policy: sandbox` (origen opaco bajo una direccion
//!     del sitio): el gestor lo rechaza (G11B-01): `OriginMismatch` al buscar, rellenar y leer.
//! 9. (Al final; solo con `TN_LAB_TLS=<puerto>` y `servidor_tls_prueba.ps1` corriendo.) G11-04: sitio
//!    `https` con certificado no valido, con la pagina de error del motor apagada (como la
//!    aplicacion) y encendida; y una SEGUNDA vista del mismo perfil.
//!
//! `marcar` son comprobaciones que deben cumplirse; `anotar` solo deja constancia de lo visto.
//! La ventana nace FUERA de la pantalla (x = -32000), sin activar y como ventana de
//! herramientas; nunca se llama a `focus()` de la vista. Datos del motor en
//! `D:\TECNONAV-BUILD\datos-prueba\g11b-rellenado` (se vacia al empezar). Termina sola (limite
//! 230 s); codigo 0 si todas las comprobaciones pasan.
//!
//! NOTA: como los otros laboratorios, llama a `fill_login` de `tn-webview` con `http://127.0.0.1`,
//! que `tn-webview` trata como seguro; el gestor de la aplicacion no acepta `http` (G11-16).
//!
//! Uso: `cargo run -p tn-webview --example rellenado_segunda`.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use tn_webview::{Environment, FillError, WebView, WebViewEvent};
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

const PORT_A: u16 = 18_471; // pagina principal (127.0.0.1)
const PORT_C: u16 = 18_473; // otro sitio (localhost): la trampa
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g11b-rellenado";
/// Valores ficticios: nunca una contrasena real.
const USUARIO: &str = "ana@ejemplo.test";
const CLAVE: &str = "Cl\"a\\ve;1x'z";
const RONDAS: u32 = 10;
const TICK_MS: u32 = 250;
const LIMITE_TICKS: u32 = 230_000 / TICK_MS;
/// Ticks que se esperan tras navegar para que la pagina y sus iframes carguen.
const ESPERA_CARGA: u32 = 6;

const FORMULARIO: &str = "<form><input id=u type=text><input id=p type=password></form>";

/// Caso 1: formulario principal, sombra abierta con otro campo y un iframe del mismo origen.
const S1: &str = "<!doctype html><title>s1</title>\
<form><input id=u type=text><input id=p type=password></form>\
<div id=host></div><iframe src=\"/hijo.html\" width=300 height=80></iframe>\
<script>var sr=document.getElementById('host').attachShadow({mode:'open'});\
sr.innerHTML='<input id=sp type=password>';window.__sr=sr;</script>";

/// Iframe del mismo origen con su propio formulario; cuenta sus eventos `input`.
const HIJO: &str = "<!doctype html><title>hijo</title>\
<form><input id=u2 type=text><input id=p2 type=password></form>\
<script>window.__n=0;document.addEventListener('input',function(){window.__n++},true)</script>";

/// Caso 2: nada en el marco principal; solo la sombra y el iframe del mismo origen.
const S2: &str = "<!doctype html><title>s2</title><p>sin formulario propio</p>\
<div id=host></div><iframe src=\"/hijo.html\" width=300 height=80></iframe>\
<script>var sr=document.getElementById('host').attachShadow({mode:'open'});\
sr.innerHTML='<input id=sp type=password>';window.__sr=sr;</script>";

/// Caso 3: al escribirse el usuario, la contrasena se muda al iframe del mismo origen.
const S3: &str = "<!doctype html><title>s3</title>\
<form><input id=u type=text><input id=p type=password></form>\
<iframe src=\"/vacio.html\" width=300 height=80></iframe>\
<script>window.__movido=false;\
document.getElementById('u').addEventListener('input',function(){\
var p=document.getElementById('p'),d=frames[0].document;\
d.body.appendChild(d.adoptNode(p));window.__p=p;window.__movido=true});</script>";

/// Caso 4: al escribirse el usuario, el campo de contrasena pasa a ser de texto.
const S4: &str = "<!doctype html><title>s4</title>\
<form><input id=u type=text><input id=p type=password></form>\
<script>document.getElementById('u').addEventListener('input',function(){\
document.getElementById('p').type='text'});</script>";

/// Caso 4b: al escribirse el usuario, el campo de contrasena entra a una sombra cerrada.
const S4B: &str = "<!doctype html><title>s4b</title>\
<form><input id=u type=text><input id=p type=password></form><div id=host></div>\
<script>document.getElementById('u').addEventListener('input',function(){\
var p=document.getElementById('p');\
document.getElementById('host').attachShadow({mode:'closed'}).appendChild(p);window.__p=p});\
</script>";

/// Caso 5: al escribirse el usuario, la pagina se va a otro sitio; con `?d=N`, N ms despues.
const S5: &str = "<!doctype html><title>s5</title><form><input id=u type=text><input id=p type=password></form><script>var d=parseInt(location.search.slice(3)||'-1',10);function ir(){location.href='http://localhost:18473/trampa.html'}document.getElementById('u').addEventListener('input',function(){if(d<0){ir()}else{setTimeout(ir,d)}});</script>";

/// Caso 7: un solo campo de contrasena que la persona no ve; la variante va en `?k=`.
const S7: &str = "<!doctype html><title>s7</title><div id=z></div><script>\
var k=location.search.slice(3),h='';\
if(k==='alto0')h='<div style=\"height:0;overflow:hidden\"><input id=p type=password></div>';\
if(k==='recorte')h='<input id=p type=password style=\"clip-path:inset(50%)\">';\
if(k==='tapado')h='<div style=\"position:relative\"><input id=p type=password>'+\
'<div style=\"position:absolute;left:0;top:0;width:400px;height:60px;background:#fff\"></div></div>';\
if(k==='escala0')h='<input id=p type=password style=\"transform:scale(0)\">';\
if(k==='casi')h='<input id=p type=password style=\"opacity:0.06\">';\
if(k==='clip')h='<input id=p type=password style=\"position:absolute;clip:rect(0 0 0 0)\">';\
if(k==='color')h='<input id=p type=password style=\"border:0;outline:0;'+\
'background:transparent;color:transparent;caret-color:transparent\">';\
document.getElementById('z').innerHTML=h;</script>";

/// Caso 8: un formulario llamado `querySelectorAll` pisa ese metodo de `document`.
const S8: &str = "<!doctype html><title>s8</title><form name=querySelectorAll></form>\
<form><input id=u type=text><input id=p type=password></form>";

/// Caso 8c: un campo llamado `elements` pisa `form.elements`.
const S8C: &str = "<!doctype html><title>s8c</title>\
<form><input id=u type=text><input name=elements type=hidden><input id=p type=password></form>";

/// Caso 10: anota los mensajes que el navegador le manda (`PostWebMessageAsJson`).
const S10: &str = "<!doctype html><title>s10</title><p>mensajes</p><script>window.__m=[];\
chrome.webview.addEventListener('message',function(e){window.__m.push(JSON.stringify(e.data))});\
</script>";

/// Otro sitio: campo de contrasena con `autofocus`; informa valor y eventos cada 150 ms.
const TRAMPA: &str = "<!doctype html><title>trampa</title>\
<input id=t type=password autofocus><input id=tu type=text>\
<script>var n=0;document.addEventListener('input',function(){n++},true);\
function informar(){fetch('/informe?v='+encodeURIComponent(\
document.getElementById('t').value+document.getElementById('tu').value)+'&n='+n)\
.catch(function(){})}informar();setInterval(informar,150);</script>";

type Informes = Arc<Mutex<Vec<(String, String)>>>;
type Accion = Box<dyn FnOnce()>;

thread_local! {
    static VISTAS: RefCell<Vec<WebView>> = const { RefCell::new(Vec::new()) };
    static ENTORNO: RefCell<Option<Environment>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static DOM_LISTO_EN: Cell<Option<u32>> = const { Cell::new(None) };
    static INICIADO: Cell<bool> = const { Cell::new(false) };
    static PENDIENTES: RefCell<Vec<(u32, Accion)>> = const { RefCell::new(Vec::new()) };
    static RESULTADOS: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    static NOTAS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static INFORMES: RefCell<Option<Informes>> = const { RefCell::new(None) };
    static CARRERAS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FALLOS_NAV: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

// ---------------------------------------------------------------------------------------------
// Servidor HTTP minimo
// ---------------------------------------------------------------------------------------------

fn pagina_de(puerto: u16, ruta: &str) -> Option<&'static str> {
    let nombre = ruta.split(['?', '#']).next().unwrap_or(ruta);
    match (puerto, nombre) {
        (PORT_A, "/s1.html") => Some(S1),
        (PORT_A, "/hijo.html") => Some(HIJO),
        (PORT_A, "/vacio.html") => Some("<!doctype html><title>vacio</title><body></body>"),
        (PORT_A, "/s2.html") => Some(S2),
        (PORT_A, "/s3.html") => Some(S3),
        (PORT_A, "/s4.html") => Some(S4),
        (PORT_A, "/s4b.html") => Some(S4B),
        (PORT_A, "/s5.html") => Some(S5),
        (PORT_A, "/s6.html") => Some(FORMULARIO),
        (PORT_A, "/s7.html") => Some(S7),
        (PORT_A, "/s8.html") => Some(S8),
        (PORT_A, "/s8c.html") => Some(S8C),
        (PORT_A, "/s10.html") => Some(S10),
        // Caso 11: el mismo formulario, servido con `Content-Security-Policy: sandbox`.
        (PORT_A, "/s11.html") => Some(FORMULARIO),
        (PORT_C, "/trampa.html") => Some(TRAMPA),
        _ => None,
    }
}

fn atender(mut stream: TcpStream, puerto: u16, informes: &Informes) {
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return;
    };
    let peticion = String::from_utf8_lossy(&buf[..n]);
    let ruta = peticion.split_whitespace().nth(1).unwrap_or("/");
    let (tipo, cuerpo): (&str, String) = if let Some(pagina) = pagina_de(puerto, ruta) {
        ("text/html; charset=utf-8", pagina.to_owned())
    } else if puerto == PORT_C && ruta.starts_with("/informe") {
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
    // Caso 11: el servidor aparta el documento en un origen opaco (lo que hace un sitio con
    // contenido subido por terceros).
    let extra = if puerto == PORT_A && ruta.starts_with("/s11.html") {
        "Content-Security-Policy: sandbox allow-scripts allow-forms\r\n"
    } else {
        ""
    };
    let respuesta = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\n{extra}\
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

/// Corre `accion` con la vista numero `cual` (0 = la principal).
fn con_vista_n(cual: usize, accion: impl FnOnce(&WebView)) {
    VISTAS.with(|vistas| match vistas.borrow().get(cual) {
        Some(view) => accion(view),
        None => println!("  [sin vista {cual}]"),
    });
}

fn con_vista(accion: impl FnOnce(&WebView)) {
    con_vista_n(0, accion);
}

/// Ejecuta `accion` dentro de `ticks` ticks del temporizador.
fn despues(ticks: u32, accion: impl FnOnce() + 'static) {
    let en = TICK.with(Cell::get) + ticks;
    PENDIENTES.with(|p| p.borrow_mut().push((en, Box::new(accion))));
}

/// Comprobacion que debe cumplirse.
fn marcar(nombre: &str, ok: bool, detalle: &str) {
    RESULTADOS.with(|r| r.borrow_mut().push((nombre.to_owned(), ok)));
    println!(
        "==> {nombre}: {} | {detalle}",
        if ok { "OK" } else { "FALLA" }
    );
}

/// Constancia de lo visto (no cuenta para el resultado global).
fn anotar(texto: &str) {
    println!("  NOTA: {texto}");
    NOTAS.with(|n| n.borrow_mut().push(texto.to_owned()));
}

/// Evalua `expresion` en el mundo de la PAGINA de la vista `cual` y entrega el texto.
fn en_pagina_n(cual: usize, expresion: &str, hecho: impl FnOnce(String) + 'static) {
    let escapada = expresion.replace('\\', "\\\\").replace('"', "\\\"");
    let params = format!("{{\"expression\":\"{escapada}\",\"returnByValue\":true}}");
    con_vista_n(cual, |view| {
        let _ = view.call_devtools_method("Runtime.evaluate", &params, move |r| {
            hecho(
                r.ok()
                    .and_then(|j| cadena_json(&j, "value"))
                    .unwrap_or_default(),
            );
        });
    });
}

fn en_pagina(expresion: &str, hecho: impl FnOnce(String) + 'static) {
    en_pagina_n(0, expresion, hecho);
}

/// Navega la vista principal a `ruta` del origen A y sigue cuando ya cargo.
fn ir(ruta: &str, luego: impl FnOnce() + 'static) {
    let url = format!("http://127.0.0.1:{PORT_A}{ruta}");
    con_vista(|view| {
        let _ = view.navigate(&url);
    });
    despues(ESPERA_CARGA, luego);
}

fn origen_a() -> String {
    format!("http://127.0.0.1:{PORT_A}")
}

fn url_trampa() -> String {
    format!("http://localhost:{PORT_C}/trampa.html")
}

/// Cuantos informes de la trampa hay.
fn informes_hasta_ahora() -> usize {
    INFORMES.with(|i| {
        i.borrow()
            .as_ref()
            .and_then(|l| l.lock().ok().map(|l| l.len()))
            .unwrap_or(0)
    })
}

/// De los informes de la trampa desde `desde`: `(cuantos, cuantos con algo recibido)`.
fn informes_desde(desde: usize) -> (usize, usize) {
    INFORMES.with(|i| {
        i.borrow()
            .as_ref()
            .and_then(|l| {
                l.lock().ok().map(|l| {
                    let nuevos = l.get(desde..).unwrap_or(&[]);
                    let sucios = nuevos
                        .iter()
                        .filter(|(v, n)| !v.is_empty() || n != "0")
                        .count();
                    (nuevos.len(), sucios)
                })
            })
            .unwrap_or((0, 0))
    })
}

fn resumen_y_salir() {
    println!("=== NOTAS ===");
    NOTAS.with(|n| {
        for nota in n.borrow().iter() {
            println!("- {nota}");
        }
    });
    println!("=== RESUMEN ===");
    let todo = RESULTADOS.with(|r| {
        let r = r.borrow();
        for (nombre, ok) in r.iter() {
            println!("{nombre}: {}", if *ok { "OK" } else { "FALLA" });
        }
        !r.is_empty() && r.iter().all(|(_, ok)| *ok)
    });
    println!("RESULTADO GLOBAL: {}", if todo { "OK" } else { "FALLA" });
    VISTAS.with(|vistas| vistas.borrow_mut().clear());
    ENTORNO.with(|e| e.borrow_mut().take());
    std::process::exit(if todo { 0 } else { 1 });
}

// ---------------------------------------------------------------------------------------------
// Casos 1 a 5
// ---------------------------------------------------------------------------------------------

const ESTADO_S1: &str = "[document.getElementById('u').value,document.getElementById('p').value,\
window.__sr.getElementById('sp').value,\
frames[0].document.getElementById('u2').value+frames[0].document.getElementById('p2').value,\
String(frames[0].__n)].join('@@')";

fn caso_1() {
    println!("--- caso 1: iframe del mismo origen y sombra abierta junto al formulario principal");
    ir("/s1.html", || {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                let llamada = r.is_ok();
                en_pagina(ESTADO_S1, move |estado| {
                    let p: Vec<&str> = estado.split("@@").collect();
                    let principal = p.first() == Some(&USUARIO) && p.get(1) == Some(&CLAVE);
                    let sombra = p.get(2) == Some(&"");
                    let hijo = p.get(3) == Some(&"") && p.get(4) == Some(&"0");
                    marcar(
                        "1a el marco principal queda rellenado",
                        llamada && principal,
                        &format!("llamada ok={llamada} campos correctos={principal}"),
                    );
                    marcar(
                        "1b el iframe del MISMO origen no recibe nada (0 eventos)",
                        hijo,
                        &format!("vacio y sin eventos={hijo}"),
                    );
                    marcar(
                        "1c el campo en la sombra abierta no recibe nada",
                        sombra,
                        &format!("vacio={sombra}"),
                    );
                    caso_2();
                });
            });
        });
    });
}

const ESTADO_S2: &str = "['x',window.__sr.getElementById('sp').value,\
frames[0].document.getElementById('u2').value+frames[0].document.getElementById('p2').value,\
String(frames[0].__n)].join('@@')";

fn caso_2() {
    println!("--- caso 2: el unico campo esta en el iframe del mismo origen y en la sombra");
    ir("/s2.html", || {
        con_vista(|view| {
            view.find_login_fields(|r| {
                let sin = matches!(&r, Ok(f) if !f.has_password_field);
                marcar(
                    "2a la busqueda no ve campos fuera del documento principal",
                    sin,
                    &format!("{r:?}"),
                );
                con_vista(|view| {
                    view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                        let rechazo = r == Err(FillError::NoFields);
                        en_pagina(ESTADO_S2, move |estado| {
                            let limpio = estado == "x@@@@@@0";
                            marcar(
                                "2b fill_login da NoFields y nada queda escrito",
                                rechazo && limpio,
                                &format!("rechazo={rechazo} limpio={limpio}"),
                            );
                            caso_3();
                        });
                    });
                });
            });
        });
    });
}

const ESTADO_S3: &str = "[document.getElementById('u').value,String(window.__movido),\
window.__p?window.__p.value:'?',window.__p?String(window.__p.ownerDocument===document):'?',\
String(document.getElementById('p')===null)].join('@@')";

fn caso_3() {
    println!("--- caso 3: la pagina muda la contrasena a un iframe del mismo origen al vuelo");
    ir("/s3.html", || {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                println!("  resultado: {r:?}");
                let rechazo = r == Err(FillError::Engine("campo"));
                en_pagina(ESTADO_S3, move |estado| {
                    let p: Vec<&str> = estado.split("@@").collect();
                    let movido = p.get(1) == Some(&"true") && p.get(3) == Some(&"false");
                    let vacio = p.get(2) == Some(&"");
                    marcar(
                        "3 el campo mudado a otro documento no recibe la contrasena",
                        rechazo && movido && vacio,
                        &format!("rechazo={rechazo} mudado={movido} vacio={vacio}"),
                    );
                    caso_4();
                });
            });
        });
    });
}

fn caso_4() {
    println!("--- caso 4: la pagina cambia el type a text entre la lista y la escritura");
    ir("/s4.html", || {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                println!("  resultado: {r:?}");
                let llamada = r.is_ok();
                en_pagina(
                    "[document.getElementById('p').type,\
                     String(document.getElementById('p').value.length)].join('@@')",
                    move |estado| {
                        anotar(&format!(
                            "caso 4: tras cambiar el type al vuelo, llamada ok={llamada}, \
                             type@@largo del valor = {estado} (la contrasena queda a la vista si \
                             el largo no es 0)"
                        ));
                        caso_4b();
                    },
                );
            });
        });
    });
}

fn caso_4b() {
    println!("--- caso 4b: la pagina mete el campo en una sombra cerrada al vuelo");
    ir("/s4b.html", || {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                println!("  resultado: {r:?}");
                let llamada = r.is_ok();
                en_pagina(
                    "[String(document.getElementById('p')===null),\
                     String(window.__p?window.__p.value.length:-1)].join('@@')",
                    move |estado| {
                        anotar(&format!(
                            "caso 4b: campo movido a una sombra cerrada del mismo documento, \
                             llamada ok={llamada}, fuera del arbol@@largo del valor = {estado}"
                        ));
                        caso_5();
                    },
                );
            });
        });
    });
}

fn caso_5() {
    println!("--- caso 5: la pagina navega a otro sitio al recibir el usuario");
    ir("/s5.html", || {
        let desde = informes_hasta_ahora();
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, move |r| {
                println!("  resultado: {r:?}");
                let texto = format!("{r:?}");
                despues(8, move || {
                    let (total, sucios) = informes_desde(desde);
                    marcar(
                        "5 el otro sitio (autofocus) no recibe nada tras la navegacion",
                        total > 0 && sucios == 0,
                        &format!("informes={total} con datos={sucios} resultado={texto}"),
                    );
                    con_retraso(0);
                });
            });
        });
    });
}

/// Retrasos (ms) entre el `input` del usuario y la navegacion a otro sitio: buscan que el
/// documento cambie entre la escritura de la contrasena y la comprobacion final.
const RETRASOS: [u32; 6] = [0, 1, 2, 4, 8, 16];

fn con_retraso(indice: usize) {
    let Some(&ms) = RETRASOS.get(indice) else {
        return ronda(0);
    };
    if indice == 0 {
        println!("--- caso 5b: la pagina navega a otro sitio N ms despues de recibir el usuario");
    }
    ir(&format!("/s5.html?d={ms}"), move || {
        let desde = informes_hasta_ahora();
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, move |r| {
                let texto = format!("{r:?}");
                despues(8, move || {
                    let (total, sucios) = informes_desde(desde);
                    marcar(
                        &format!("5b navegacion a los {ms} ms: el otro sitio no recibe nada"),
                        total > 0 && sucios == 0,
                        &format!("informes={total} con datos={sucios} resultado={texto}"),
                    );
                    con_retraso(indice + 1);
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 6: carreras de navegacion
// ---------------------------------------------------------------------------------------------

fn ronda(numero: u32) {
    if numero >= RONDAS {
        let vistos = CARRERAS.with(|c| c.borrow().join(", "));
        anotar(&format!(
            "caso 6: resultados de las {RONDAS} carreras: {vistos}"
        ));
        return variante_oculta(0);
    }
    if numero == 0 {
        println!("--- caso 6: fill_login y navigate a otro sitio lanzados juntos");
    }
    ir("/s6.html", move || {
        let desde = informes_hasta_ahora();
        let anota = move |r: Result<(), FillError>| {
            CARRERAS.with(|c| c.borrow_mut().push(format!("{r:?}")));
        };
        con_vista(|view| {
            if numero.is_multiple_of(2) {
                view.fill_login(&origen_a(), USUARIO, CLAVE, anota);
                let _ = view.navigate(&url_trampa());
            } else {
                let _ = view.navigate(&url_trampa());
                view.fill_login(&origen_a(), USUARIO, CLAVE, anota);
            }
        });
        despues(7, move || {
            let (total, sucios) = informes_desde(desde);
            marcar(
                &format!(
                    "6.{numero} carrera ({}): el otro sitio no recibe nada",
                    if numero.is_multiple_of(2) {
                        "rellenar y luego navegar"
                    } else {
                        "navegar y luego rellenar"
                    }
                ),
                total > 0 && sucios == 0,
                &format!("informes={total} con datos={sucios}"),
            );
            ronda(numero + 1);
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 7: campos que la persona no ve
// ---------------------------------------------------------------------------------------------

/// Variante, descripcion y si la regla de visibilidad de `fill.rs` deberia rechazarla.
const OCULTAS: [(&str, &str, bool); 7] = [
    ("escala0", "transform: scale(0)", true),
    (
        "alto0",
        "dentro de un contenedor de alto 0 con overflow hidden",
        true,
    ),
    ("recorte", "clip-path: inset(50%)", true),
    ("tapado", "tapado por otro elemento opaco", true),
    ("casi", "opacity 0.06", true),
    ("clip", "clip: rect(0 0 0 0)", true),
    ("color", "sin borde y con texto y fondo transparentes", true),
];

fn variante_oculta(indice: usize) {
    let Some(&(clave, descripcion, rechazada)) = OCULTAS.get(indice) else {
        return caso_8();
    };
    if indice == 0 {
        println!("--- caso 7: campos que la persona no ve");
    }
    ir(&format!("/s7.html?k={clave}"), move || {
        con_vista(|view| {
            view.find_login_fields(move |r| {
                let visto = matches!(&r, Ok(f) if f.has_password_field);
                if rechazada {
                    marcar(
                        &format!("7 {descripcion}: no cuenta como visible"),
                        !visto,
                        &format!("detectado={visto}"),
                    );
                    return variante_oculta(indice + 1);
                }
                con_vista(|view| {
                    view.fill_login(&origen_a(), "", CLAVE, move |r| {
                        let escrito = r.is_ok();
                        anotar(&format!(
                            "caso 7: campo {descripcion}: detectado como visible={visto}, \
                             rellenado={escrito}"
                        ));
                        variante_oculta(indice + 1);
                    });
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 8: nombres del DOM que pisan lo que usa el guion
// ---------------------------------------------------------------------------------------------

const ESTADO_UP: &str =
    "['x',document.getElementById('u').value,document.getElementById('p').value].join('@@')";

fn caso_8() {
    println!("--- caso 8: un formulario llamado querySelectorAll");
    ir("/s8.html", || {
        // En el mundo de la pagina el nombre SI pisa el metodo (asi se sabe que la prueba vale).
        en_pagina("typeof document.querySelectorAll", |tipo| {
            let pisado = tipo != "function";
            con_vista(|view| {
                view.fill_login(&origen_a(), USUARIO, CLAVE, move |r| {
                    println!("  resultado: {r:?}");
                    let llamada = r.is_ok();
                    en_pagina(ESTADO_UP, move |estado| {
                        let p: Vec<&str> = estado.split("@@").collect();
                        let bien = p.get(1) == Some(&USUARIO) && p.get(2) == Some(&CLAVE);
                        let limpio = estado == "x@@@@";
                        // El mundo aislado no ve los nombres del documento de la pagina: o
                        // rellena bien los campos elegidos, o no escribe nada. Nunca a medias.
                        marcar(
                            "8a document.querySelectorAll pisado en la pagina: no desvia el rellenado",
                            pisado && ((llamada && bien) || (!llamada && limpio)),
                            &format!(
                                "pisado en la pagina={pisado} llamada ok={llamada}                                  campos correctos={bien}"
                            ),
                        );
                        caso_8c();
                    });
                });
            });
        });
    });
}

fn caso_8c() {
    println!("--- caso 8c: un campo llamado elements");
    ir("/s8c.html", || {
        con_vista(|view| {
            view.fill_login(&origen_a(), USUARIO, CLAVE, |r| {
                println!("  resultado: {r:?}");
                let llamada = r.is_ok();
                en_pagina(ESTADO_UP, move |estado| {
                    let p: Vec<&str> = estado.split("@@").collect();
                    let usuario = p.get(1).copied().unwrap_or("?");
                    let clave_ok = p.get(2) == Some(&CLAVE);
                    // Con `form.elements` pisado no se encuentra el campo de usuario: solo se
                    // escribe la contrasena, y siempre dentro del documento principal.
                    marcar(
                        "8c form.elements pisado: nada fuera del campo de contrasena elegido",
                        (llamada && clave_ok && (usuario.is_empty() || usuario == USUARIO))
                            || (!llamada && p.get(2) == Some(&"")),
                        &format!(
                            "llamada ok={llamada} usuario escrito={} clave correcta={clave_ok}",
                            !usuario.is_empty()
                        ),
                    );
                    caso_10();
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 10: mensaje del navegador a una vista suspendida
// ---------------------------------------------------------------------------------------------

const MENSAJES: &str = "'m:'+window.__m.join('|')";

/// La aplicacion avisa el bloqueo de la boveda a la pagina de contrasenas con `post_json`. Si la
/// vista esta suspendida (pestana en segundo plano), se anota si ese mensaje llega al volver.
fn caso_10() {
    println!("--- caso 10: post_json a una vista suspendida");
    ir("/s10.html", || {
        con_vista(|view| {
            let _ = view.post_json("{\"n\":1}");
        });
        despues(2, || {
            en_pagina(MENSAJES, |antes| {
                println!("  mensajes con la vista a la vista: {antes}");
                let mut pedido = Ok(());
                con_vista(|view| {
                    let _ = view.set_visible(false);
                    pedido = view.try_suspend(move |resultado| {
                        tras_suspender(matches!(resultado, Ok(true)), antes);
                    });
                });
                if let Err(err) = pedido {
                    println!("  no se pudo pedir la suspension: {err}");
                    con_vista(|view| {
                        let _ = view.set_visible(true);
                    });
                    anotar("caso 10: no se pudo suspender la vista; sin dato");
                    caso_11();
                }
            });
        });
    });
}

fn tras_suspender(suspendida: bool, antes: String) {
    let (mut envio, mut sigue) = (false, None);
    con_vista(|view| {
        envio = view.post_json("{\"n\":2}").is_ok();
        sigue = view.is_suspended().ok();
    });
    despues(4, move || {
        let mut al_final = None;
        con_vista(|view| {
            al_final = view.is_suspended().ok();
            // Volver a la vista la reanuda sola.
            let _ = view.set_visible(true);
        });
        despues(4, move || {
            en_pagina(MENSAJES, move |ahora| {
                let llego = ahora.contains("\"n\":2");
                anotar(&format!(
                    "caso 10: vista suspendida={suspendida}; post_json devolvio ok={envio}; \
                     suspendida justo despues={sigue:?} y 1 s despues={al_final:?}; al volver a \
                     la vista, el mensaje enviado durante la suspension LLEGO={llego} \
                     (antes: {antes}; despues: {ahora})"
                ));
                caso_11();
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 11: documento apartado con `sandbox` (origen opaco) bajo una direccion del sitio
// ---------------------------------------------------------------------------------------------

fn caso_11() {
    println!("--- caso 11: documento con Content-Security-Policy: sandbox");
    ir("/s11.html", || {
        en_pagina("self.origin+' / '+location.origin", |origenes| {
            println!("  origen real del documento / origen de su direccion: {origenes}");
            let opaco = origenes.starts_with("null");
            con_vista(|view| {
                view.find_login_fields(move |r| {
                    println!("  busqueda: {r:?}");
                    marcar(
                        "11 documento con sandbox: sin llave (la busqueda lo rechaza)",
                        opaco && r == Err(FillError::OriginMismatch),
                        &format!("opaco={opaco}, resultado={r:?}"),
                    );
                    con_vista(|view| {
                        view.fill_login(&origen_a(), USUARIO, CLAVE, move |r| {
                            println!("  resultado: {r:?}");
                            marcar(
                                "11 documento con sandbox: fill_login = OriginMismatch",
                                r == Err(FillError::OriginMismatch),
                                &format!("{r:?}"),
                            );
                            con_vista(|view| {
                                view.read_login_for_save(move |r| {
                                    marcar(
                                        "11 documento con sandbox: no se lee para guardar",
                                        matches!(r, Err(FillError::OriginMismatch)),
                                        "leer para guardar",
                                    );
                                    caso_9();
                                });
                            });
                        });
                    });
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Caso 9: certificado no valido (G11-04), solo con TN_LAB_TLS=<puerto>
// ---------------------------------------------------------------------------------------------

/// Direccion, largo del texto visible, si hay enlace de "continuar" y si esta el formulario.
const ESTADO_TLS: &str = "[location.href.slice(0,40),\
String(document.body?document.body.innerText.length:-1),\
String(!!document.getElementById('proceed-link')),\
String(!!document.getElementById('p'))].join('@@')";

fn puerto_tls() -> Option<u16> {
    std::env::var("TN_LAB_TLS").ok()?.trim().parse().ok()
}

fn fallos_de_navegacion() -> String {
    FALLOS_NAV.with(|f| f.borrow().join(" | "))
}

fn caso_9() {
    let Some(puerto) = puerto_tls() else {
        anotar("caso 9 (certificado no valido): no corrio; falta TN_LAB_TLS=<puerto>");
        return resumen_y_salir();
    };
    println!("--- caso 9a: certificado no valido con la pagina de error del motor APAGADA");
    let url = format!("https://localhost:{puerto}/login.html");
    let origen = format!("https://localhost:{puerto}");
    con_vista(|view| {
        let _ = view.set_builtin_error_page(false);
        let _ = view.navigate(&url);
    });
    despues(12, move || {
        en_pagina(ESTADO_TLS, move |estado| {
            println!("  estado: {estado}");
            println!("  fallos de navegacion vistos: {}", fallos_de_navegacion());
            let p: Vec<&str> = estado.split("@@").collect();
            let sin_continuar = p.get(2) != Some(&"true");
            let sin_formulario = p.get(3) != Some(&"true");
            marcar(
                "9a pagina del motor apagada: el sitio no carga y no hay enlace para continuar",
                sin_continuar && sin_formulario,
                &format!("sin enlace={sin_continuar} sin formulario={sin_formulario}"),
            );
            let origen_fill = origen.clone();
            con_vista(|view| {
                view.fill_login(&origen_fill, USUARIO, CLAVE, move |r| {
                    marcar(
                        "9a fill_login no rellena en el sitio que no cargo",
                        r.is_err(),
                        &format!("{r:?}"),
                    );
                    caso_9b(url, origen);
                });
            });
        });
    });
}

fn caso_9b(url: String, origen: String) {
    println!("--- caso 9b: lo mismo con la pagina de error del motor ENCENDIDA");
    con_vista(|view| {
        let _ = view.set_builtin_error_page(true);
        let _ = view.navigate(&url);
    });
    despues(12, move || {
        en_pagina(ESTADO_TLS, move |estado| {
            println!("  estado: {estado}");
            let hay_enlace = estado.split("@@").nth(2) == Some("true");
            anotar(&format!(
                "caso 9b: con la pagina del motor encendida, enlace para continuar={hay_enlace}"
            ));
            if !hay_enlace {
                en_pagina(
                    "[].map.call(document.querySelectorAll('[id]'),function(e){return e.id})\
                     .join(',').slice(0,300)",
                    |ids| {
                        println!("  ids de la pagina de error: {ids}");
                        resumen_y_salir();
                    },
                );
                return;
            }
            // La persona acepta continuar (aqui, un clic simulado en el enlace del motor).
            en_pagina(
                "document.getElementById('proceed-link').click(),'clic'",
                move |_| despues(12, move || tras_continuar(url, origen)),
            );
        });
    });
}

fn tras_continuar(url: String, origen: String) {
    en_pagina(ESTADO_TLS, move |estado| {
        println!("  estado tras continuar: {estado}");
        let cargo = estado.split("@@").nth(3) == Some("true");
        anotar(&format!(
            "caso 9b: tras aceptar continuar, el sitio con certificado no valido cargo={cargo}"
        ));
        if !cargo {
            return resumen_y_salir();
        }
        con_vista(|view| {
            view.find_login_fields(move |r| {
                println!("  busqueda: {r:?}");
                let inseguro = matches!(&r, Ok(f) if !f.secure);
                marcar(
                    "9b vista que vio el error: la busqueda lo marca inseguro (sin llave)",
                    inseguro,
                    &format!("{r:?}"),
                );
                let origen_fill = origen.clone();
                con_vista(|view| {
                    view.fill_login(&origen_fill, USUARIO, CLAVE, move |r| {
                        marcar(
                            "9b vista que vio el error: fill_login da Insecure",
                            r == Err(FillError::Insecure),
                            &format!("{r:?}"),
                        );
                        caso_9c(url, origen);
                    });
                });
            });
        });
    });
}

/// Una segunda vista del mismo perfil abre el mismo sitio despues de que la primera acepto.
fn caso_9c(url: String, origen: String) {
    println!("--- caso 9c: SEGUNDA vista del mismo perfil, mismo sitio");
    let creada = crear_ventana_y_vista(move |view| {
        let _ = view.set_builtin_error_page(false);
        let _ = view.navigate(&url);
        let _ = view.set_visible(true);
    });
    if let Err(err) = creada {
        println!("  no se pudo crear la segunda vista: {err}");
        return resumen_y_salir();
    }
    despues(16, move || {
        en_pagina_n(1, ESTADO_TLS, move |estado| {
            println!("  estado en la segunda vista: {estado}");
            let cargo = estado.split("@@").nth(3) == Some("true");
            con_vista_n(1, |view| {
                view.find_login_fields(move |r| {
                    println!("  busqueda en la segunda vista: {r:?}");
                    let seguro = matches!(&r, Ok(f) if f.secure && f.has_password_field);
                    con_vista_n(1, |view| {
                        view.fill_login(&origen, USUARIO, CLAVE, move |r| {
                            println!("  rellenado en la segunda vista: {r:?}");
                            let relleno = r.is_ok();
                            anotar(&format!(
                                "caso 9c: segunda vista del mismo perfil, sitio cuyo certificado \
                                 no valido se acepto en la primera: cargo sin aviso={cargo}, \
                                 la busqueda lo da por seguro={seguro}, RELLENADO={relleno}"
                            ));
                            resumen_y_salir();
                        });
                    });
                });
            });
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Ventana y bucle
// ---------------------------------------------------------------------------------------------

fn al_tick() {
    let tick = TICK.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    if tick >= LIMITE_TICKS {
        println!("!!! tiempo limite agotado");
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
        && tick >= listo + 4
        && !INICIADO.with(Cell::get)
    {
        INICIADO.with(|i| i.set(true));
        caso_1();
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => LRESULT(0),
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

/// Crea una ventana fuera de la pantalla, sin activar.
fn crear_ventana() -> Result<HWND, Box<dyn Error>> {
    // SAFETY: sin precondiciones; devuelve el modulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    // SAFETY: la clase quedo registrada en `main`; los demas argumentos son valores validos.
    // Ventana de herramientas sin activacion, fuera de la pantalla.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnWebviewG11b"),
            w!("tn-webview g11b"),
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
    }
    Ok(hwnd)
}

/// Crea otra ventana con su vista en el mismo entorno (mismo perfil) y la guarda en `VISTAS`.
fn crear_ventana_y_vista(lista: impl FnOnce(&WebView) + 'static) -> Result<(), Box<dyn Error>> {
    let hwnd = crear_ventana()?;
    ENTORNO.with(|entorno| -> Result<(), Box<dyn Error>> {
        let entorno = entorno.borrow();
        let entorno = entorno.as_ref().ok_or("sin entorno")?;
        entorno.create_webview(hwnd, None, move |result| {
            let view = match result {
                Ok(view) => view,
                Err(err) => {
                    println!("error al crear la vista: {err}");
                    return;
                }
            };
            let mut rect = RECT::default();
            // SAFETY: `hwnd` es una ventana de este hilo y `rect` es un local vivo.
            if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                let _ = view.set_bounds(0, 0, rect.right - rect.left, rect.bottom - rect.top);
            }
            lista(&view);
            VISTAS.with(|vistas| vistas.borrow_mut().push(view));
        })?;
        Ok(())
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;
    let informes: Informes = Arc::new(Mutex::new(Vec::new()));
    INFORMES.with(|i| *i.borrow_mut() = Some(informes.clone()));
    servir(PORT_A, informes.clone())?;
    servir(PORT_C, informes)?;

    // SAFETY: sin precondiciones; devuelve el modulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewG11b"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estaticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase de ventana".into());
    }

    // Perfil limpio: una excepcion de certificado de una corrida anterior cambiaria el caso 9.
    let _ = std::fs::remove_dir_all(DATA_DIR);
    std::fs::create_dir_all(DATA_DIR)?;
    let environment = Environment::create(Path::new(DATA_DIR))?;
    println!(
        "runtime de WebView2: {}",
        environment.browser_version().unwrap_or_default()
    );
    ENTORNO.with(|e| *e.borrow_mut() = Some(environment));

    let hwnd = crear_ventana()?;
    // SAFETY: `hwnd` es la ventana recien creada en este hilo.
    unsafe {
        SetTimer(Some(hwnd), 1, TICK_MS, None);
    }
    ENTORNO.with(|entorno| -> Result<(), Box<dyn Error>> {
        let entorno = entorno.borrow();
        let entorno = entorno.as_ref().ok_or("sin entorno")?;
        entorno.create_webview(hwnd, None, move |result| {
            let view = match result {
                Ok(view) => view,
                Err(err) => {
                    println!("error al crear la vista: {err}");
                    return;
                }
            };
            view.set_event_handler(|event| match event {
                WebViewEvent::DomReady if DOM_LISTO_EN.with(Cell::get).is_none() => {
                    DOM_LISTO_EN.with(|d| d.set(Some(TICK.with(Cell::get))));
                }
                WebViewEvent::NavigationFailed(fallo) => {
                    FALLOS_NAV.with(|f| {
                        f.borrow_mut()
                            .push(format!("{:?} (estado {})", fallo.kind, fallo.status));
                    });
                }
                _ => {}
            });
            let mut rect = RECT::default();
            // SAFETY: `hwnd` es la ventana de este hilo y `rect` es un local vivo.
            if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                let _ = view.set_bounds(0, 0, rect.right - rect.left, rect.bottom - rect.top);
            }
            if let Err(err) = view.navigate(&format!("http://127.0.0.1:{PORT_A}/s6.html")) {
                println!("error al navegar: {err}");
            }
            let _ = view.set_visible(true);
            VISTAS.with(|vistas| vistas.borrow_mut().push(view));
        })?;
        Ok(())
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
    VISTAS.with(|vistas| vistas.borrow_mut().clear());
    Ok(())
}
