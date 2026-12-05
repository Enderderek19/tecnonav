//! Prueba de laboratorio de las passkeys de la bóveda (G14) con el módulo real (`passkeys.rs` y
//! `passkeys.js`), contra una página local en `http://localhost` y con datos ficticios. La "bóveda"
//! es una lista en memoria.
//!
//! No prueba el paso a Windows: abriría su diálogo en la pantalla de quien la corre.
//!
//! Ventana fuera de la pantalla y sin activar. Datos en `D:\TECNONAV-BUILD\datos-prueba\g14`.
//! Uso: `cargo run -p tn-webview --example passkeys`. Termina con `TODO BIEN` o con lo que falló.

use std::{
    cell::{Cell, RefCell},
    error::Error,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread,
};

use tn_webview::{Environment, PasskeyEvent, PasskeyKey, WebView, WebViewEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
            RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow, TranslateMessage, WM_DESTROY,
            WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        },
    },
    core::w,
};
use zeroize::Zeroizing;

const PORT: u16 = 18_482;
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g14";

const PAGINA: &str = r#"<!doctype html><title>g14</title><script>
function b64(b){return btoa(String.fromCharCode.apply(null,new Uint8Array(b)))}
function un(s){return Uint8Array.from(atob(s),c=>c.charCodeAt(0))}
function cuenta(a){var d=new Uint8Array(a);return 'cnt='+((d[33]<<24|d[34]<<16|d[35]<<8|d[36])>>>0)+' uv='+((d[32]>>2)&1)+' bs='+((d[32]>>4)&1)}
function opC(ex,extra){var p={challenge:new Uint8Array(32),rp:{name:'Prueba'},
user:{id:new Uint8Array([1,2,3,4]),name:'ana@ejemplo.test',displayName:'Ana'},
pubKeyCredParams:[{type:'public-key',alg:-7},{type:'public-key',alg:-257}],timeout:4000,
excludeCredentials:(ex?[{type:'public-key',id:un(ex)}]:[])};return {publicKey:Object.assign(p,extra||{})}}
async function crear(ex,extra){try{var c=await navigator.credentials.create(opC(ex,extra));return 'OK '+b64(c.rawId)}catch(e){return 'ERR '+e.name}}
async function usar(id,extra){try{var c=await navigator.credentials.get(Object.assign({publicKey:{challenge:new Uint8Array(32),timeout:3000,
userVerification:'required',allowCredentials:(id?[{type:'public-key',id:un(id)}]:[])}},extra||{}));
return 'OK '+b64(c.rawId)+' '+cuenta(c.response.authenticatorData)+' uh='+(c.response.userHandle?b64(c.response.userHandle):'-')}catch(e){return 'ERR '+e.name+' '+e.message}}
async function varias(id,n){var r='';for(var i=0;i<n;i++){await new Promise(f=>setTimeout(f,150));var u=await usar(id);if(u.slice(0,2)!=='OK'){r+=' '+i+':'+u}}return 'fallas='+(r||'0')}
async function cancelado(){var a=new AbortController();setTimeout(function(){a.abort()},400);return usar('',{signal:a.signal})}
async function espera(){var a=new AbortController(),r=usar('',{mediation:'conditional',signal:a.signal});return Promise.race([r,new Promise(function(f){setTimeout(function(){f('sigue esperando');a.abort()},2500)})])}
async function esperaYSuelta(){var a=new AbortController();var r=usar('',{mediation:'conditional',signal:a.signal});setTimeout(function(){a.abort()},500);return r}
async function dos(){var r=await Promise.all([usar(''),usar('')]);return r.map(function(x){return x.slice(0,19).trim()}).join('|').slice(0,40)}
async function ajeno(){try{await navigator.credentials.get({publicKey:{challenge:new Uint8Array(32),timeout:3000,rpId:'otro.test'}});return 'OK'}catch(e){return 'ERR '+e.name}}
function marco(){var f=document.createElement('iframe');document.body.appendChild(f);return f.contentWindow}
async function desdeMarco(){var w=marco();try{w.chrome.webview.postMessage({tnpk:1,t:'c',i:77,rp:'localhost',u:'x'})}catch(e){return 'sin canal'}
await new Promise(function(f){setTimeout(f,700)});return 'hecho'}
async function robo(id){var w=marco(),nat=w.CredentialsContainer.prototype.get;return new Promise(function(ok){
chrome.webview.addEventListener('message',function(e){if(!e.data||e.data.tnpk!==99){return}if(e.data.r!=='go'){ok('respuesta '+e.data.r);return}
nat.call(w.navigator.credentials,{publicKey:{challenge:new Uint8Array(32),timeout:3000,allowCredentials:[{type:'public-key',id:un(id)}]}})
.then(function(c){ok('FIRMA '+c.response.signature.byteLength+' uh='+(c.response.userHandle?'si':'-'))},function(e){ok('ERR '+e.name)})});
chrome.webview.postMessage({tnpk:1,t:'c',i:99,rp:'localhost',u:'ana'})})}
async function directo(){return usar('')}
async function plataforma(){return 'uvpaa='+await PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()+
' cond='+await PublicKeyCredential.isConditionalMediationAvailable()+' caps='+(PublicKeyCredential.getClientCapabilities?(await PublicKeyCredential.getClientCapabilities()).conditionalGet:'-')+
' marca='+(chrome.webview.tnpk===true)}
</script><p>g14</p>"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Modo {
    Aceptar,
    Negar,
    /// Crear, pero la bóveda no pudo guardar.
    Perder,
    /// No responde (la persona todavía no decide).
    Callar,
    /// Entrega una clave marcada con el sitio que dijo la página, sea cual sea.
    Ajena,
}

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static GUARDADAS: RefCell<Vec<PasskeyKey>> = const { RefCell::new(Vec::new()) };
    static AVISOS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static MODO: Cell<Modo> = const { Cell::new(Modo::Aceptar) };
    static FALLAS: Cell<u32> = const { Cell::new(0) };
    static TICKS: Cell<u32> = const { Cell::new(0) };
    static LISTA: Cell<bool> = const { Cell::new(false) };
    static EMPEZO: Cell<bool> = const { Cell::new(false) };
}

fn servir() -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", PORT))?;
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let respuesta = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
                 Cache-Control: no-store\r\nConnection: close\r\n\r\n{PAGINA}",
                PAGINA.len()
            );
            let _ = stream.write_all(respuesta.as_bytes());
        }
    });
    Ok(())
}

fn copia(k: &PasskeyKey) -> PasskeyKey {
    PasskeyKey {
        id: k.id.clone(),
        rp_id: k.rp_id.clone(),
        key: Zeroizing::new(k.key.to_string()),
        user_id: k.user_id.clone(),
        user: k.user.clone(),
        name: k.name.clone(),
        counter: -1,
    }
}

fn con_vista(f: impl FnOnce(&WebView)) {
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            f(view);
        }
    });
}

/// Hace el papel de la aplicación.
fn atender(evento: PasskeyEvent) {
    AVISOS.with(|a| a.borrow_mut().push(format!("{evento:?}")));
    match evento {
        PasskeyEvent::Use {
            id, allow, rp_id, ..
        } => con_vista(|view| match MODO.get() {
            Modo::Negar => view.passkey_deny(id),
            Modo::Callar => {}
            Modo::Ajena => GUARDADAS.with(|g| {
                if let Some(k) = g.borrow().last() {
                    let key = PasskeyKey { rp_id, ..copia(k) };
                    view.passkey_use(id, key);
                }
            }),
            Modo::Aceptar | Modo::Perder => GUARDADAS.with(|g| {
                let g = g.borrow();
                let hallada = g
                    .iter()
                    .rev()
                    .find(|k| allow.is_empty() || allow.contains(&k.id));
                match hallada {
                    Some(k) => view.passkey_use(id, copia(k)),
                    None => view.passkey_pass(id),
                }
            }),
        }),
        PasskeyEvent::Create { id, rp_id, .. } => con_vista(|view| match MODO.get() {
            Modo::Negar => view.passkey_deny(id),
            Modo::Callar | Modo::Ajena => {}
            Modo::Aceptar | Modo::Perder => {
                let todas = GUARDADAS.with(|g| g.borrow().iter().map(|k| k.id.clone()).collect());
                view.passkey_create(id, &rp_id, todas);
            }
        }),
        PasskeyEvent::Created { id, key } => {
            let bien = MODO.get() != Modo::Perder;
            if bien {
                GUARDADAS.with(|g| g.borrow_mut().push(key));
            }
            con_vista(|view| view.passkey_saved(id, bien));
        }
        PasskeyEvent::Ended { .. } | PasskeyEvent::Gone => {}
    }
}

fn valor(json: &str) -> Option<String> {
    let marca = "\"value\":\"";
    let resto = &json[json.find(marca)? + marca.len()..];
    Some(resto[..resto.find('"')?].to_owned())
}

fn evaluar(expresion: &str, hecho: impl FnOnce(String) + 'static) {
    let params = format!(
        "{{\"expression\":\"{}\",\"awaitPromise\":true,\"returnByValue\":true,\"userGesture\":true}}",
        expresion.replace('\\', "\\\\").replace('"', "\\\"")
    );
    con_vista(|view| {
        let _ = view.call_devtools_method("Runtime.evaluate", &params, move |r| {
            let texto = r.unwrap_or_else(|e| format!("FALLO {e}"));
            hecho(valor(&texto).unwrap_or(texto));
        });
    });
}

/// Un paso: modo, expresión y cómo tiene que empezar la respuesta. Con `sin avisos:` delante, la
/// aplicación tampoco tiene que haberse enterado de nada.
type Paso = (Modo, &'static str, &'static str);

const PASOS: &[Paso] = &[
    (
        Modo::Aceptar,
        "plataforma()",
        "uvpaa=true cond=true caps=true marca=true",
    ),
    (Modo::Negar, "crear('')", "ERR NotAllowedError"),
    (Modo::Perder, "crear('')", "ERR NotAllowedError"),
    (Modo::Aceptar, "crear('')", "OK "),
    (Modo::Aceptar, "crear('@')", "ERR InvalidStateError"),
    (
        Modo::Aceptar,
        "usar('')",
        "OK @ cnt=0 uv=1 bs=1 uh=AQIDBA==",
    ),
    (Modo::Aceptar, "usar('@')", "OK @ cnt=0"),
    (Modo::Aceptar, "varias('@',30)", "fallas=0"),
    (Modo::Negar, "usar('@')", "ERR NotAllowedError"),
    (Modo::Callar, "cancelado()", "ERR AbortError"),
    (Modo::Aceptar, "usar('@')", "OK @"),
    (Modo::Callar, "espera()", "sigue esperando"),
    (Modo::Aceptar, "espera()", "OK @ cnt=0"),
    (Modo::Callar, "esperaYSuelta()", "ERR AbortError"),
    (Modo::Aceptar, "espera()", "OK @ cnt=0"),
    (Modo::Aceptar, "usar('@')", "OK @"),
    // Dos a la vez: el primero, que no alcanzó a seguir, recibe su no.
    (Modo::Aceptar, "dos()", "ERR NotAllowedError|OK @"),
    // El motor no deja usar una clave de otro sitio aunque estuviera puesta.
    (Modo::Ajena, "ajeno()", "ERR SecurityError"),
    // Los marcos no hablan con TECNO NAV.
    (Modo::Aceptar, "desdeMarco()", "sin avisos:hecho"),
    // Aceptar «crear» no deja firmar con las que ya hay: la firma es de la clave de relleno
    // (Ed25519, 64 bytes; las de verdad son DER) y no dice de quién es la cuenta.
    (Modo::Aceptar, "robo('@')", "FIRMA 64 uh=-"),
    (Modo::Aceptar, "usar('@')", "OK @"),
];

/// Entre paso y paso se espera un poco: hay un tope de pedidos por segundo.
fn paso(n: usize) {
    let Some(&(modo, expresion, espera)) = PASOS.get(n) else {
        return salir();
    };
    let ultima = GUARDADAS.with(|g| g.borrow().last().map(|k| k.id.clone()));
    let ultima = ultima.unwrap_or_default();
    MODO.set(modo);
    AVISOS.with(|a| a.borrow_mut().clear());
    let expresion_final = format!(
        "new Promise(f=>setTimeout(f,300)).then(()=>{})",
        expresion.replace('@', &ultima)
    );
    evaluar(&expresion_final, move |r| {
        let ultima = GUARDADAS.with(|g| g.borrow().last().map(|k| k.id.clone()));
        let espera = espera.replace('@', &ultima.unwrap_or_default());
        let callada = AVISOS.with(|a| a.borrow().is_empty());
        let bien = match espera.strip_prefix("sin avisos:") {
            Some(espera) => r.starts_with(espera) && callada,
            // La respuesta de `dos()` viene recortada.
            None => r.starts_with(&espera) || (expresion == "dos()" && espera.starts_with(&r)),
        };
        if !bien {
            FALLAS.set(FALLAS.get() + 1);
        }
        println!(
            "{} {n} {modo:?} {expresion}: {r}   {:?}",
            if bien { "bien " } else { "FALLA" },
            AVISOS.with(|a| {
                let avisos = a.borrow();
                avisos.iter().take(8).cloned().collect::<Vec<_>>()
            })
        );
        paso(n + 1);
    });
}

fn salir() {
    match FALLAS.get() {
        0 => println!("TODO BIEN"),
        n => println!("FALLARON {n}"),
    }
    // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
    unsafe { PostQuitMessage(0) };
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let n = TICKS.get() + 1;
            TICKS.set(n);
            if LISTA.get() && !EMPEZO.replace(true) {
                paso(0);
            }
            if n > 360 {
                println!("!!! tiempo agotado");
                FALLAS.set(FALLAS.get() + 1);
                salir();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            salir();
            LRESULT(0)
        }
        // SAFETY: argumentos recibidos tal cual de la cola de mensajes.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    tn_webview::init_com()?;
    servir()?;
    // SAFETY: sin precondiciones; devuelve el módulo del ejecutable.
    let instance = unsafe { GetModuleHandleW(None) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance.into(),
        lpszClassName: w!("TnWebviewPasskeys"),
        ..Default::default()
    };
    // SAFETY: `class` vive durante la llamada y apunta a datos estáticos.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err("no se pudo registrar la clase de ventana".into());
    }
    // SAFETY: la clase quedó registrada; ventana de herramientas sin activación, fuera de la
    // pantalla.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("TnWebviewPasskeys"),
            w!("tn-webview passkeys"),
            WS_OVERLAPPEDWINDOW,
            -32_000,
            100,
            900,
            600,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `hwnd` es la ventana recién creada en este hilo; no activa.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 250, None);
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
            if matches!(event, WebViewEvent::DomReady) {
                println!("página lista");
                LISTA.set(true);
            }
        });
        if let Err(err) = view.enable_passkeys(atender) {
            println!("no se encendieron las passkeys: {err}");
        }
        let _ = view.navigate(&format!("http://localhost:{PORT}/"));
        let _ = view.set_visible(true);
        VIEW.with(|slot| *slot.borrow_mut() = Some(view));
    })?;
    let mut msg = MSG::default();
    // SAFETY: bucle de mensajes estándar en el hilo que creó la ventana.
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
