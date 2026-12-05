//! SPIKE G14 (prueba, no es parte del producto): ¿el autenticador virtual del motor (dominio
//! `WebAuthn` del protocolo de depuración) sirve para las passkeys de la bóveda?
//!
//! Lo que se pregunta, contra una página local en `http://localhost` (datos ficticios):
//! 1. `WebAuthn.enable` y `addVirtualAuthenticator` funcionan en WebView2.
//! 2. `navigator.credentials.create` sale sola y `credentialAdded` entrega la clave privada.
//! 3. Con `addCredential` y `signCount: -1`, `get` firma con contador 0 siempre y con las banderas
//!    de respaldo (BE y BS) que se pidieron.
//! 4. Una credencial de otro `rpId` no sirve (lo hace cumplir el motor, no nosotros).
//! 5. Sin ninguna credencial, `get` falla y no se queda esperando para siempre.
//! 6. `excludeCredentials` con la credencial cargada: `InvalidStateError`.
//! 7. Tras `disable` no queda autenticador.
//!
//! Ventana fuera de la pantalla y sin activar. Datos en `D:\TECNONAV-BUILD\datos-prueba\g14`.
//! Uso: `cargo run -p tn-webview --example spike_passkeys`.

use std::{
    cell::RefCell,
    error::Error,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    thread,
};

use tn_webview::{DevToolsSubscription, Environment, WebView, WebViewEvent};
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

const PORT: u16 = 18_481;
const DATA_DIR: &str = r"D:\TECNONAV-BUILD\datos-prueba\g14";

const PAGINA: &str = r#"<!doctype html><title>g14</title><script>
function b64(b){return btoa(String.fromCharCode.apply(null,new Uint8Array(b))).replace(/\+/g,'-').replace(/\//g,'_').replace(/=+$/,'')}
function un(s){return Uint8Array.from(atob(s.replace(/-/g,'+').replace(/_/g,'/')),c=>c.charCodeAt(0))}
function datos(a){var d=new Uint8Array(a),f=d[32];
return 'up='+(f&1)+' uv='+((f>>2)&1)+' be='+((f>>3)&1)+' bs='+((f>>4)&1)+' at='+((f>>6)&1)+' cnt='+((d[33]<<24|d[34]<<16|d[35]<<8|d[36])>>>0)}
async function crear(ex,rk){try{var c=await navigator.credentials.create({publicKey:{challenge:new Uint8Array(32),
rp:{name:'Prueba'},user:{id:new Uint8Array([1,2,3,4]),name:'ana@ejemplo.test',displayName:'Ana'},
pubKeyCredParams:[{type:'public-key',alg:-7},{type:'public-key',alg:-257}],timeout:8000,
excludeCredentials:(ex?[{type:'public-key',id:un(ex)}]:[]),
authenticatorSelection:{residentKey:rk||'required',userVerification:'required'}}});
return 'OK id='+c.id+' '+datos(c.response.getAuthenticatorData())+' tr='+c.response.getTransports()+' alg='+c.response.getPublicKeyAlgorithm()}
catch(e){return 'ERR '+e.name+': '+e.message}}
async function usar(rp,id){try{var c=await navigator.credentials.get({publicKey:{challenge:new Uint8Array(32),timeout:6000,
rpId:rp||undefined,userVerification:'required',allowCredentials:(id?[{type:'public-key',id:un(id)}]:[])}});
return 'OK id='+c.id+' '+datos(c.response.authenticatorData)+' uh='+(c.response.userHandle?b64(c.response.userHandle):'-')}
catch(e){return 'ERR '+e.name+': '+e.message}}
async function plataforma(){return 'uvpaa='+await PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable()+
' cond='+await PublicKeyCredential.isConditionalMediationAvailable()}
</script><p>g14</p>"#;

type Hecho = Box<dyn FnOnce(String)>;

thread_local! {
    static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    static SUBS: RefCell<Vec<DevToolsSubscription>> = const { RefCell::new(Vec::new()) };
    static CREADAS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static USADAS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static TICKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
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

fn valor(json: &str, clave: &str) -> Option<String> {
    let marca = format!("\"{clave}\":");
    let resto = json[json.find(&marca)? + marca.len()..].trim_start();
    if let Some(texto) = resto.strip_prefix('"') {
        let mut salida = String::new();
        let mut chars = texto.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(salida),
                '\\' => salida.push(chars.next()?),
                otro => salida.push(otro),
            }
        }
        None
    } else {
        let fin = resto.find([',', '}']).unwrap_or(resto.len());
        Some(resto[..fin].to_owned())
    }
}

fn cdp(metodo: &'static str, params: &str, hecho: impl FnOnce(String) + 'static) {
    let hecho: Hecho = Box::new(hecho);
    VIEW.with(|v| {
        if let Some(view) = v.borrow().as_ref() {
            let _ = view.call_devtools_method(metodo, params, move |r| {
                hecho(match r {
                    Ok(texto) => texto,
                    Err(err) => format!("FALLO {metodo}: {err}"),
                });
            });
        }
    });
}

fn evaluar(expresion: &str, hecho: impl FnOnce(String) + 'static) {
    let params = format!(
        "{{\"expression\":\"{}\",\"awaitPromise\":true,\"returnByValue\":true,\"userGesture\":true}}",
        expresion.replace('\\', "\\\\").replace('"', "\\\"")
    );
    cdp("Runtime.evaluate", &params, move |r| {
        hecho(valor(&r, "value").unwrap_or(r));
    });
}

const AUTENTICADOR: &str = r#"{"options":{"protocol":"ctap2","ctap2Version":"ctap2_1","transport":"internal","hasResidentKey":true,"hasUserVerification":true,"isUserVerified":true,"automaticPresenceSimulation":true,"defaultBackupEligibility":true,"defaultBackupState":true}}"#;

fn armar(hecho: impl FnOnce(String) + 'static) {
    cdp("WebAuthn.enable", "{}", |r| {
        println!("enable: {r}");
        cdp("WebAuthn.addVirtualAuthenticator", AUTENTICADOR, |r| {
            println!("addVirtualAuthenticator: {r}");
            hecho(valor(&r, "authenticatorId").unwrap_or_default());
        });
    });
}

fn inicio() {
    for (aviso, lista) in [
        ("WebAuthn.credentialAdded", 0u8),
        ("WebAuthn.credentialAsserted", 1),
    ] {
        let sub = VIEW.with(|v| {
            v.borrow().as_ref().map(|view| {
                view.subscribe_devtools_event(aviso, move |json| {
                    println!("  [{aviso}] {json}");
                    if lista == 0 {
                        CREADAS.with(|c| c.borrow_mut().push(json));
                    } else {
                        USADAS.with(|c| c.borrow_mut().push(json));
                    }
                })
            })
        });
        match sub {
            Some(Ok(sub)) => SUBS.with(|s| s.borrow_mut().push(sub)),
            otro => println!("sin aviso {aviso}: {:?}", otro.map(|r| r.map(|_| ()))),
        }
    }
    evaluar("plataforma()", |r| {
        println!("0 sin autenticador virtual: {r}");
        armar(|_| {
            evaluar("plataforma()", |r| println!("0b con autenticador: {r}"));
            evaluar("crear()", |r| {
                println!("1 crear: {r}");
                let id = r
                    .split("id=")
                    .nth(1)
                    .and_then(|t| t.split(' ').next())
                    .unwrap_or_default()
                    .to_owned();
                evaluar(&format!("crear('{id}')"), move |r| {
                    println!("6 crear con excluida: {r}");
                    evaluar("crear('','discouraged')", move |r| {
                        println!("1b crear no residente: {r}");
                        cdp("WebAuthn.disable", "{}", move |r| {
                            println!("disable: {r}");
                            segundo(id);
                        });
                    });
                });
            });
        });
    });
}

fn credencial(json: &str, rp: &str, contador: &str) -> String {
    let id = valor(json, "credentialId").unwrap_or_default();
    let clave = valor(json, "privateKey").unwrap_or_default();
    let usuario = valor(json, "userHandle").unwrap_or_default();
    format!(
        "\"credential\":{{\"credentialId\":\"{id}\",\"isResidentCredential\":true,\"rpId\":\"{rp}\",\
         \"privateKey\":\"{clave}\",\"userHandle\":\"{usuario}\",\"signCount\":{contador},\
         \"userName\":\"ana\",\"backupEligibility\":true,\"backupState\":true}}"
    )
}

fn segundo(id: String) {
    let Some(json) = CREADAS.with(|c| c.borrow().first().cloned()) else {
        println!("!!! no hubo credentialAdded");
        salir();
        return;
    };
    armar(move |aut| {
        let params = format!(
            "{{\"authenticatorId\":\"{aut}\",{}}}",
            credencial(&json, "localhost", "-1")
        );
        cdp("WebAuthn.addCredential", &params, move |r| {
            println!("addCredential (contador -1): {r}");
            evaluar("usar()", move |r| {
                println!("3 usar (descubrible): {r}");
                evaluar(&format!("usar('localhost','{id}')"), move |r| {
                    println!("3b usar (por id): {r}");
                    evaluar("usar('otro.test')", move |r| {
                        println!("4 rpId ajeno: {r}");
                        tercero(json);
                    });
                });
            });
        });
    });
}

fn tercero(json: String) {
    cdp("WebAuthn.disable", "{}", move |_| {
        armar(move |aut| {
            let params = format!(
                "{{\"authenticatorId\":\"{aut}\",{}}}",
                credencial(&json, "otro.test", "-1")
            );
            cdp("WebAuthn.addCredential", &params, move |r| {
                println!("addCredential de otro.test: {r}");
                evaluar("usar()", move |r| {
                    println!("4b credencial de otro sitio: {r}");
                    cdp("WebAuthn.disable", "{}", |r| {
                        println!("disable: {r}");
                        cdp("WebAuthn.addVirtualAuthenticator", AUTENTICADOR, |r| {
                            println!("7 tras disable: {r}");
                            salir();
                        });
                    });
                });
            });
        });
    });
}

fn salir() {
    println!("fin");
    // SAFETY: sin precondiciones; pide salir del bucle de mensajes.
    unsafe { PostQuitMessage(0) };
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            let n = TICKS.with(|t| {
                t.set(t.get() + 1);
                t.get()
            });
            if n == 12 {
                inicio();
            }
            if n > 240 {
                println!("!!! tiempo agotado");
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
        lpszClassName: w!("TnWebviewG14"),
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
            w!("TnWebviewG14"),
            w!("tn-webview g14"),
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
            }
        });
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
    SUBS.with(|s| s.borrow_mut().clear());
    VIEW.with(|slot| slot.borrow_mut().take());
    Ok(())
}
