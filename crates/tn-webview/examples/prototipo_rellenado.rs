//! PROTOTIPO G8a (prueba, no es parte del producto): rellenado seguro de un campo de
//! contrasena por el protocolo de depuracion (CDP), segun `docs/contrasenas.md` 3.3 a 3.5.
//!
//! Comprueba cuatro puntos contra una pagina local servida en `127.0.0.1`:
//! 1. `Page.createIsolatedWorld` funciona en el marco principal (con el `frameId` de
//!    `Page.getFrameTree`).
//! 2. `Runtime.evaluate` en ese mundo ve el DOM pero NO las variables globales de la pagina.
//! 3. `DOM.focus` + `Input.insertText` rellena un `<input type=password>` y la pagina recibe
//!    eventos `input` con `isTrusted`; se prueba tambien el respaldo (asignar `value` desde el
//!    mundo aislado y disparar `input`/`change`).
//! 4. Un iframe de OTRO origen (otro puerto de `127.0.0.1`) se detecta por el arbol de marcos y
//!    el prototipo se niega a rellenarlo.
//!
//! No registra ningun guion permanente (no usa `AddScriptToExecuteOnDocumentCreated`). El valor
//! de prueba es ficticio. La ventana nace FUERA de la pantalla (x = -32000), sin activar y como
//! ventana de herramientas; nunca se llama a `focus()` de la vista, asi que no quita el foco.
//! Los datos del motor viven en `D:\TECNONAV-BUILD\datos-prueba\g8a`. Termina sola (limite 60 s)
//! con codigo 0 si los cuatro puntos pasan.
//!
//! Uso: `cargo run -p tn-webview --example prototipo_rellenado`.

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

const PORT_A: u16 = 18_441; // pagina principal
const PORT_B: u16 = 18_442; // iframe: otro origen
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g8a";
/// Valor ficticio: nunca una contrasena real.
const VALOR_PRUEBA: &str = "clave-de-prueba-123";
/// Tick del temporizador de la prueba (ms) y tiempo limite total.
const TICK_MS: u32 = 250;
const LIMITE_TICKS: u32 = 60_000 / TICK_MS;

/// Pagina principal: define una variable global y un espia sobre el setter de `value` en el
/// mundo de la pagina; registra los eventos de dos campos de contrasena; incrusta el iframe.
const PAGINA_A: &str = "<!doctype html><title>G8a prueba</title>\
<input id=u type=text><input id=p type=password><input id=p2 type=password>\
<iframe id=f src=\"http://127.0.0.1:18442/hijo.html\" width=300 height=80></iframe>\
<script>\
window.secreto='x';window.__log=[];window.__spy=[];\
var d=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');\
Object.defineProperty(HTMLInputElement.prototype,'value',\
{get:function(){return d.get.call(this)},\
set:function(v){window.__spy.push('set:'+this.id);d.set.call(this,v)},configurable:true});\
['p','p2'].forEach(function(id){var el=document.getElementById(id);\
['beforeinput','input','change'].forEach(function(t){el.addEventListener(t,function(e){\
window.__log.push(id+':'+e.type+':'+e.isTrusted+':'+(e.inputType||'-'))})})});\
</script>";

/// Pagina del iframe (otro origen): informa su valor al servidor cada 400 ms.
const PAGINA_B: &str = "<!doctype html><title>hijo</title><input id=q type=password>\
<script>window.__n=0;var q=document.getElementById('q');\
q.addEventListener('input',function(){window.__n++});\
setInterval(function(){fetch('/estado?v='+encodeURIComponent(q.value)+'&n='+window.__n)\
.catch(function(){})},400);</script>";

/// Informes del iframe recibidos por el servidor: `(valor, eventos)`.
type Informes = Arc<Mutex<Vec<(String, String)>>>;

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static DOM_LISTO_EN: Cell<Option<u32>> = const { Cell::new(None) };
    static INICIADO: Cell<bool> = const { Cell::new(false) };
    static FINAL_EN: Cell<Option<u32>> = const { Cell::new(None) };
    /// Resultado de cada uno de los cuatro puntos.
    static PUNTOS: RefCell<[Option<bool>; 4]> = const { RefCell::new([None; 4]) };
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
    } else if puerto == PORT_B && ruta.starts_with("/hijo.html") {
        ("text/html; charset=utf-8", PAGINA_B.to_owned())
    } else if puerto == PORT_B && ruta.starts_with("/estado") {
        let consulta = ruta.split_once('?').map_or("", |(_, q)| q);
        let mut valor = String::new();
        let mut eventos = String::new();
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
// Utilidades de JSON (sin dependencias: la respuesta de CDP es regular)
// ---------------------------------------------------------------------------------------------

/// Cadena de `"clave":"..."` buscada a partir de `desde` (sin interpretar escapes mas alla de
/// `\"` y `\\`).
fn cadena_json(json: &str, desde: usize, clave: &str) -> Option<String> {
    let marca = format!("\"{clave}\":\"");
    let inicio = desde + json.get(desde..)?.find(&marca)? + marca.len();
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

/// Numero de `"clave":123` buscado desde `desde`.
fn numero_json(json: &str, clave: &str) -> Option<i64> {
    let marca = format!("\"{clave}\":");
    let inicio = json.find(&marca)? + marca.len();
    let texto: String = json
        .get(inicio..)?
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    texto.parse().ok()
}

// ---------------------------------------------------------------------------------------------
// CDP
// ---------------------------------------------------------------------------------------------

/// Llama un metodo de CDP en la vista de la prueba; `hecho` recibe el JSON o el error.
fn cdp(metodo: &'static str, params: &str, hecho: impl FnOnce(Result<String, String>) + 'static) {
    let llamada = VIEW.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|view| view.call_devtools_method(metodo, params, hecho))
    });
    match llamada {
        Some(Ok(())) => {}
        Some(Err(err)) => println!("  [error al llamar {metodo}: {err}]"),
        None => println!("  [sin vista para llamar {metodo}]"),
    }
}

/// Recorta una respuesta larga para la consola.
fn corto(texto: &str) -> String {
    const MAX: usize = 260;
    if texto.chars().count() <= MAX {
        texto.to_owned()
    } else {
        let mut recorte: String = texto.chars().take(MAX).collect();
        recorte.push_str("...");
        recorte
    }
}

fn marcar(punto: usize, ok: bool, detalle: &str) {
    PUNTOS.with(|p| p.borrow_mut()[punto - 1] = Some(ok));
    println!(
        "==> PUNTO {punto}: {} | {detalle}",
        if ok { "OK" } else { "FALLA" }
    );
}

/// Evalua `expresion` en un contexto (o en el mundo de la pagina si `contexto` es `None`) y
/// devuelve por `hecho` el valor de cadena resultante.
fn evaluar(contexto: Option<i64>, expresion: &str, hecho: impl FnOnce(String) + 'static) {
    let escapada = expresion.replace('\\', "\\\\").replace('"', "\\\"");
    let ctx = contexto.map_or(String::new(), |c| format!(",\"contextId\":{c}"));
    let params = format!("{{\"expression\":\"{escapada}\",\"returnByValue\":true{ctx}}}");
    cdp(
        "Runtime.evaluate",
        &params,
        move |resultado| match resultado {
            Ok(json) => {
                println!("  Runtime.evaluate -> {}", corto(&json));
                hecho(cadena_json(&json, 0, "value").unwrap_or_default());
            }
            Err(err) => {
                println!("  Runtime.evaluate fallo: {err}");
                hecho(String::new());
            }
        },
    );
}

/// Marco del arbol: `(id, origen)`.
struct Marco {
    id: String,
    origen: String,
}

fn leer_arbol(json: &str) -> Option<(Marco, Vec<Marco>)> {
    // CDP serializa las claves en orden alfabetico: `childFrames` va ANTES que `frame`, asi que
    // el marco principal no es el primero del texto. Se distingue por no tener `parentId`
    // (que en cada marco va entre `id` y `securityOrigin`).
    let mut principal = None;
    let mut hijos = Vec::new();
    let mut desde = 0;
    while let Some(pos) = json.get(desde..).and_then(|s| s.find("\"frame\":{")) {
        let inicio = desde + pos;
        desde = inicio + 9;
        let (Some(id), Some(origen)) = (
            cadena_json(json, inicio, "id"),
            cadena_json(json, inicio, "securityOrigin"),
        ) else {
            continue;
        };
        let fin = inicio + json.get(inicio..)?.find("\"securityOrigin\"")?;
        let es_hijo = json.get(inicio..fin)?.contains("\"parentId\"");
        let marco = Marco { id, origen };
        if es_hijo {
            hijos.push(marco);
        } else if principal.is_none() {
            principal = Some(marco);
        }
    }
    Some((principal?, hijos))
}

/// Cadena de la prueba, paso 1: arbol de marcos.
fn paso_arbol() {
    println!("--- Page.getFrameTree");
    cdp("Page.getFrameTree", "{}", |resultado| {
        let Ok(json) = resultado else {
            println!("  getFrameTree fallo: {resultado:?}");
            return;
        };
        println!("  respuesta: {}", corto(&json));
        let Some((principal, hijos)) = leer_arbol(&json) else {
            println!("  no se pudo leer el arbol de marcos");
            return;
        };
        println!(
            "  marco principal: id={} origen={}; marcos hijos: {}",
            principal.id,
            principal.origen,
            hijos.len()
        );
        paso_mundo(principal, hijos);
    });
}

/// Paso 2: mundo aislado en el marco principal (punto 1) y su vista del DOM (punto 2).
fn paso_mundo(principal: Marco, hijos: Vec<Marco>) {
    println!("--- Page.createIsolatedWorld (marco principal)");
    let params = format!(
        "{{\"frameId\":\"{}\",\"worldName\":\"tn-gestor\",\"grantUniveralAccess\":false}}",
        principal.id
    );
    cdp("Page.createIsolatedWorld", &params, move |resultado| {
        let contexto = resultado
            .as_deref()
            .ok()
            .and_then(|json| numero_json(json, "executionContextId"));
        println!("  respuesta: {resultado:?}");
        let Some(contexto) = contexto else {
            marcar(
                1,
                false,
                "createIsolatedWorld no devolvio executionContextId",
            );
            return;
        };
        marcar(
            1,
            true,
            &format!("mundo aislado creado, executionContextId={contexto}"),
        );

        println!("--- Runtime.evaluate en el mundo aislado (punto 2)");
        evaluar(
            Some(contexto),
            "typeof window.secreto + '|' + typeof window.__log + '|' + typeof window.__spy + '|' \
             + document.title + '|' + (document.getElementById('p') ? 'dom-ok' : 'dom-no')",
            move |aislado| {
                println!("  mundo aislado ve: {aislado}");
                println!("--- Runtime.evaluate en el mundo de la pagina (control)");
                evaluar(None, "typeof window.secreto", move |pagina| {
                    println!("  mundo de la pagina ve typeof secreto = {pagina}");
                    let ok = aislado == "undefined|undefined|undefined|G8a prueba|dom-ok"
                        && pagina == "string";
                    marcar(
                        2,
                        ok,
                        &format!(
                            "aislado='{aislado}' (esperado undefined|undefined|undefined|G8a \
                             prueba|dom-ok); pagina typeof secreto='{pagina}' (esperado string)"
                        ),
                    );
                    paso_relleno(principal, hijos, contexto);
                });
            },
        );
    });
}

/// Paso 3: `DOM.focus` + `Input.insertText` en el campo del marco principal (punto 3).
fn paso_relleno(principal: Marco, hijos: Vec<Marco>, contexto: i64) {
    // Politica de origen: solo se rellena si el marco coincide byte a byte con el guardado.
    let guardado = format!("http://127.0.0.1:{PORT_A}");
    if principal.origen != guardado {
        marcar(
            3,
            false,
            &format!(
                "origen del marco {} != guardado {guardado}",
                principal.origen
            ),
        );
        paso_iframes(principal, hijos);
        return;
    }
    println!("--- origen del marco principal coincide con el guardado: se rellena");
    println!("--- Runtime.evaluate (sin returnByValue) para obtener el objectId del campo");
    let params =
        format!("{{\"expression\":\"document.getElementById('p')\",\"contextId\":{contexto}}}");
    cdp("Runtime.evaluate", &params, move |resultado| {
        let object_id = resultado
            .as_deref()
            .ok()
            .and_then(|json| cadena_json(json, 0, "objectId"));
        println!("  respuesta: {}", corto(&format!("{resultado:?}")));
        let Some(object_id) = object_id else {
            marcar(3, false, "no se obtuvo el objectId del campo");
            paso_iframes(principal, hijos);
            return;
        };
        println!("--- DOM.focus {{objectId}}");
        let params = format!("{{\"objectId\":\"{object_id}\"}}");
        cdp("DOM.focus", &params, move |foco| {
            println!("  DOM.focus -> {foco:?}");
            println!("--- Input.insertText (valor ficticio)");
            let params = format!("{{\"text\":\"{VALOR_PRUEBA}\"}}");
            cdp("Input.insertText", &params, move |texto| {
                println!("  Input.insertText -> {texto:?}");
                leer_campo(principal, hijos, contexto);
            });
        });
    });
}

/// Lee, desde el mundo de la pagina (como lo veria la pagina), lo que recibio el campo.
fn leer_campo(principal: Marco, hijos: Vec<Marco>, contexto: i64) {
    println!("--- lectura desde la pagina: valor, eventos y espia del setter");
    evaluar(
        None,
        "document.getElementById('p').value + '#' + window.__log.filter(function(x){return \
         x.indexOf('p:')===0}).join(';') + '#' + window.__spy.join(',') + '#' + \
         (document.activeElement ? document.activeElement.id : '-')",
        move |lectura| {
            let partes: Vec<&str> = lectura.split('#').collect();
            let valor = partes.first().copied().unwrap_or("");
            let eventos = partes.get(1).copied().unwrap_or("");
            let espia = partes.get(2).copied().unwrap_or("");
            let activo = partes.get(3).copied().unwrap_or("");
            println!(
                "  valor presente: {} | eventos: [{eventos}] | espia del setter: [{espia}] | \
                 activo: {activo}",
                valor == VALOR_PRUEBA
            );
            let confianza = eventos.contains("p:input:true");
            marcar(
                3,
                valor == VALOR_PRUEBA && confianza,
                &format!(
                    "valor rellenado={}, input con isTrusted=true={confianza}, \
                     setter del valor llamado desde la pagina: {}",
                    valor == VALOR_PRUEBA,
                    !espia.is_empty()
                ),
            );
            paso_respaldo(principal, hijos, contexto);
        },
    );
}

/// Respaldo: asignar `value` desde el mundo aislado y disparar `input` y `change`.
fn paso_respaldo(principal: Marco, hijos: Vec<Marco>, contexto: i64) {
    println!("--- respaldo: value asignado desde el mundo aislado + input/change (campo p2)");
    let expresion = format!(
        "(function(){{var e=document.getElementById('p2');e.value='{VALOR_PRUEBA}';\
         e.dispatchEvent(new Event('input',{{bubbles:true}}));\
         e.dispatchEvent(new Event('change',{{bubbles:true}}));return 'hecho'}})()"
    );
    evaluar(Some(contexto), &expresion, move |_| {
        evaluar(
            None,
            "document.getElementById('p2').value + '#' + window.__log.filter(function(x){return \
             x.indexOf('p2:')===0}).join(';') + '#' + window.__spy.join(',')",
            move |lectura| {
                let partes: Vec<&str> = lectura.split('#').collect();
                let valor = partes.first().copied().unwrap_or("");
                let eventos = partes.get(1).copied().unwrap_or("");
                let espia = partes.get(2).copied().unwrap_or("");
                println!(
                    "  RESPALDO valor presente: {} | eventos: [{eventos}] | espia: [{espia}]",
                    valor == VALOR_PRUEBA
                );
                println!(
                    "  RESPALDO isTrusted=false en sus eventos: {}",
                    eventos.contains("p2:input:false")
                );
                paso_iframes(principal, hijos);
            },
        );
    });
}

/// Paso 4: marcos hijos de otro origen se detectan y no se rellenan.
fn paso_iframes(principal: Marco, hijos: Vec<Marco>) {
    println!("--- marcos hijos detectados por el arbol: {}", hijos.len());
    let mut negados = 0;
    for hijo in &hijos {
        if hijo.origen == principal.origen {
            println!(
                "  hijo {} de MISMO origen: en la version 1 tampoco se rellena",
                hijo.id
            );
            negados += 1;
        } else {
            println!(
                "  hijo {} de OTRO origen ({}), distinto de {}: NEGADO, no se crea mundo \
                 aislado ni se envia ningun comando a ese marco",
                hijo.id, hijo.origen, principal.origen
            );
            negados += 1;
        }
    }
    // Espera a que el iframe informe de su estado (el prototipo no toca el iframe).
    let en = TICK.with(Cell::get) + 8;
    FINAL_EN.with(|f| f.set(Some(en)));
    PUNTOS.with(|p| {
        // Se completa en `finalizar` con lo que reporte el servidor; aqui solo se anota la
        // deteccion.
        if hijos.is_empty() || negados != hijos.len() {
            p.borrow_mut()[3] = Some(false);
        }
    });
}

/// Cierre del punto 4 con lo que informo el iframe y resumen final.
fn finalizar() {
    let informes = INFORMES.with(|i| i.borrow().clone());
    let ultimo = informes
        .as_ref()
        .and_then(|i| i.lock().ok().and_then(|l| l.last().cloned()));
    let total = informes
        .as_ref()
        .and_then(|i| i.lock().ok().map(|l| l.len()))
        .unwrap_or(0);
    println!("--- informes del iframe de otro origen: {total}; ultimo = {ultimo:?}");
    let ya_falla = PUNTOS.with(|p| p.borrow()[3] == Some(false));
    match ultimo {
        Some((valor, eventos)) => {
            let vacio = valor.is_empty() && eventos == "0";
            marcar(
                4,
                !ya_falla && vacio,
                &format!(
                    "iframe detectado y negado; su campo quedo vacio={vacio} (eventos={eventos})"
                ),
            );
        }
        None => marcar(
            4,
            false,
            "el iframe no informo (no se pudo comprobar que quedo vacio)",
        ),
    }
    resumen_y_salir();
}

fn resumen_y_salir() {
    let puntos = PUNTOS.with(|p| *p.borrow());
    println!("=== RESUMEN ===");
    for (i, p) in puntos.iter().enumerate() {
        println!(
            "punto {}: {}",
            i + 1,
            match p {
                Some(true) => "OK",
                Some(false) => "FALLA",
                None => "SIN EJECUTAR",
            }
        );
    }
    let todo = puntos.iter().all(|p| *p == Some(true));
    println!("RESULTADO GLOBAL: {}", if todo { "OK" } else { "FALLA" });
    VIEW.with(|slot| slot.borrow_mut().take());
    std::process::exit(if todo { 0 } else { 1 });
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
        println!("!!! tiempo limite de 60 s agotado");
        resumen_y_salir();
    }
    if let Some(en) = FINAL_EN.with(Cell::get)
        && tick >= en
    {
        FINAL_EN.with(|f| f.set(None));
        finalizar();
        return;
    }
    // Espera 1,5 s tras DOMContentLoaded para que el iframe cargue y arranque su informe.
    if let Some(listo) = DOM_LISTO_EN.with(Cell::get)
        && tick >= listo + 6
        && !INICIADO.with(Cell::get)
    {
        INICIADO.with(|i| i.set(true));
        paso_arbol();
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
        lpszClassName: w!("TnWebviewG8a"),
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
            w!("TnWebviewG8a"),
            w!("tn-webview g8a"),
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
