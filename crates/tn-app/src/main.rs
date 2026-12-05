//! Binario tecnonav.exe: arranque, bucle de mensajes y cableado.

#![forbid(unsafe_code)]
// Nunca se abre consola junto a la ventana, tampoco en la versión de desarrollo: lo que
// haría falta ver queda en el registro (`logs\tecnonav.log` dentro de la carpeta de datos).
#![windows_subsystem = "windows"]

mod address;
mod app;
mod context_window;
mod crash_page;
mod dev_flags;
mod error_page;
mod favicon_cache;
#[cfg(test)]
mod g11_segunda;
mod importer;
mod instance;
mod logging;
mod memory_file;
mod page_icons;
mod paused_sites;
mod persona_gate;
mod pip;
mod private_window;
mod proton_import;
mod push_service;
mod registry_file;
mod session_file;
mod settings;
mod shield;
mod shortcuts;
mod store_worker;
mod theme_file;
mod tor;
mod update;
mod vault_flow;
mod vault_gesture;
mod vault_service;

use std::{
    cell::{Cell, RefCell},
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::mpsc::Receiver,
    time::Duration,
};

use tn_profiles::{DataRoot, MAIN_CONTEXT_ID, PersonaId, Registry};
use tn_shell::{ShellEvent, Window};
use tn_shield::Loaded;

use crate::{
    app::{App, AppEvent, AppPaths, AppPersona, Mailbox, ShieldRefresh, WinId, WindowFactory},
    context_window::Target,
    instance::InstanceLock,
    persona_gate::{Gate, GateStep},
    private_window::PrivateKind,
    settings::Settings,
};

const WINDOW_TITLE: &str = "TECNO NAV";
// La sesión y las pestañas usan el mismo número para el contexto principal que `tn-profiles`.
const _: () = assert!(tn_tabs::DEFAULT_CONTEXT == MAIN_CONTEXT_ID);
/// Las listas del escudo se vuelven a bajar si tienen más de un día.
const SHIELD_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// La ventana privada no baja ni revisa listas: usa las que ya hay, y lo único que sale a la red
/// son las páginas. Un plazo que nunca vence.
const PRIVATE_LIST_AGE: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);

fn main() -> ExitCode {
    let process_start = std::time::Instant::now();
    let Some(root) = DataRoot::locate() else {
        eprintln!("No se encontró la carpeta de datos locales de Windows (LOCALAPPDATA).");
        return ExitCode::FAILURE;
    };
    // Si el instalador de una versión nueva está corriendo, se espera a que termine: abrir ahora
    // abriría la versión vieja a medio reemplazar. Solo se mira si hay un instalador bajado.
    if update::has_installer(&update::dir_in(root.path())) {
        tn_shell::wait_for_installer(std::time::Duration::from_secs(120));
    }

    // Las marcas de una ventana de contexto se separan; el resto son direcciones iniciales, que
    // pasan por las mismas reglas que la barra de direcciones.
    let (private, args) = private_window::take_flag(env::args().skip(1).collect());
    let (target, texts) = context_window::parse(args);
    let urls: Vec<String> = texts
        .iter()
        .filter_map(|arg| address::resolve(arg))
        .collect();
    if let Some(kind) = private {
        return run_private(&root, kind, urls, process_start);
    }

    let claim_start = std::time::Instant::now();
    let registry = Registry::load(&root, store_worker::now_ms());
    // Ventana de un contexto que pidió otra ventana. Una persona con clave necesita el boleto de
    // la ventana que ya la desbloqueó; sin él (o con una persona o un contexto que no existen) se
    // abre como siempre, con el selector si hace falta.
    let target = target.filter(|t| {
        let Some(persona) = registry.persona(&t.persona) else {
            return false;
        };
        persona.context(t.context).is_some()
            && (!persona.has_password()
                || t.ticket.as_deref().is_some_and(|token| {
                    context_window::take_ticket(&root.persona_dir(&t.persona), t.context, token)
                }))
    });
    // Una ventana por contexto: si la de este ya está abierta, recibe las direcciones y se trae
    // al frente (al reabrir las ventanas al arrancar, no se la toca).
    let mut context_lock = None;
    if let Some(t) = &target {
        let dir = root.persona_dir(&t.persona);
        let name = context_window::lock_name(t.context);
        match instance::claim_named(&dir, &name) {
            Ok(instance::Claim::First(lock)) => context_lock = Some(lock),
            Ok(instance::Claim::Running) => {
                // Sin direcciones, otra ventana pidió este perfil (la página de perfiles, el
                // menú de perfiles): solo se trae al frente. Como entrega vacía, la ventana
                // abierta volvería a preguntar el perfil (1.15.4).
                let deliver = || {
                    if urls.is_empty() {
                        instance::hand_off_front_named(&dir, &name)
                    } else {
                        instance::hand_off_named(&dir, &name, &urls)
                    }
                };
                return if t.restore || deliver() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            Err(err) => eprintln!("No se pudo comprobar la ventana del contexto: {err}"),
        }
    }
    let is_main_window = target.as_ref().is_none_or(|t| t.context == MAIN_CONTEXT_ID);

    // Una sola ventana principal por carpeta de datos. La segunda entrega sus direcciones y
    // sale sin abrir el registro: rotarlo le movería el archivo a la primera. La ventana de un
    // contexto secundario no lo pide: abrir TECNO NAV con ella abierta abre la principal.
    let lock = match is_main_window.then(|| instance::claim(root.path())) {
        None => None,
        Some(Ok(instance::Claim::First(lock))) => Some(lock),
        // La principal de un contexto pedido por otra ventana sigue aunque haya otra.
        Some(Ok(instance::Claim::Running)) if target.is_some() => None,
        Some(Ok(instance::Claim::Running)) => {
            return if instance::hand_off(root.path(), &urls) {
                ExitCode::SUCCESS
            } else {
                tn_shell::show_notice(
                    WINDOW_TITLE,
                    "TECNO NAV ya está abierto, pero no respondió. Espere un momento e intente de nuevo.",
                );
                ExitCode::FAILURE
            };
        }
        // Sin candado se sigue: es preferible abrir a no abrir.
        Some(Err(err)) => {
            eprintln!("No se pudo comprobar otra instancia: {err}");
            None
        }
    };

    let logs_dir = root.logs_dir();
    if let Err(err) = logging::init(&logs_dir, &context_window::log_stem(target.as_ref())) {
        eprintln!("No se pudo abrir el registro: {err}");
    }
    logging::install_panic_hook(logs_dir);
    log::info!("TECNO NAV {} inicia", env!("CARGO_PKG_VERSION"));
    // Abrir TECNO NAV sin direcciones con una versión nueva lista: se instala ahora y se vuelve
    // a abrir solo. Con direcciones (un enlace) no se hace esperar: se instala al cerrar.
    if lock.is_some() && target.is_none() && urls.is_empty() && install_update_on_start(&root) {
        return ExitCode::SUCCESS;
    }
    if lock.is_some() {
        purge_private_leftovers(&root);
    }
    log::info!(
        "candado de instancia en {} µs",
        claim_start.elapsed().as_micros()
    );

    let target = target.map(|t| (t, context_lock));
    match run(
        &root,
        &root,
        registry,
        urls,
        lock,
        target,
        None,
        None,
        process_start,
    ) {
        Ok((code, engines)) => {
            log::info!("cierre normal");
            install_pending_update(&root, engines);
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
        Err(err) => {
            log::error!("no se pudo iniciar: {err}");
            eprintln!("No se pudo iniciar TECNO NAV: {err}");
            // El ejecutable no tiene consola: sin este aviso la ventana se cerraría sin
            // explicación. El texto no lleva el error (puede traer rutas).
            tn_shell::show_notice(
                WINDOW_TITLE,
                startup_failure_text(tn_webview::runtime_installed()),
            );
            ExitCode::FAILURE
        }
    }
}

/// Todo lo que hace falta para abrir una persona: se prepara antes del selector y se usa una
/// sola vez.
struct Launch {
    root: DataRoot,
    window: Rc<Window>,
    mailbox: Mailbox,
    /// Cómo se abre otra ventana del mismo perfil (Ctrl+N, mover una pestaña).
    new_window: WindowFactory,
    /// Candado de la carpeta de datos, para anotar en él la ventana al frente.
    main_lock: Rc<RefCell<Option<InstanceLock>>>,
    settings_path: PathBuf,
    settings: Settings,
    internal_pages: PathBuf,
    engine_args: String,
    shield_updates: Receiver<Loaded>,
    process_start: std::time::Instant,
    /// Ventana privada: sin candados, sesión ni base en disco (ver `private_window`).
    private: Option<PrivateKind>,
    /// Ventana con Tor: avisos del avance de la conexión (ver `tor`).
    tor_events: Option<Receiver<tor::TorStatus>>,
    /// Carpeta de las listas del escudo (la de siempre, también en la ventana privada).
    shield_dir: PathBuf,
}

impl Launch {
    /// Arma el controlador de la ventana del contexto `context` de la persona `id` y lo
    /// arranca: pide el entorno de WebView2 de esa persona, restaura la sesión del contexto y
    /// abre `urls`. Con `context_lock` ya se tiene el candado de la ventana; si no, se pide, y si
    /// otra ventana ya tiene este contexto, recibe `urls` y se devuelve `None` (esta se cierra).
    /// Con `restore_others`, se reabren las ventanas de los otros contextos que quedaron abiertas.
    fn open(
        self,
        registry: Registry,
        id: PersonaId,
        urls: Vec<String>,
        context: u32,
        context_lock: Option<InstanceLock>,
        restore_others: bool,
    ) -> Result<Option<Rc<RefCell<App>>>, Box<dyn Error>> {
        let persona = registry
            .persona(&id)
            .cloned()
            .ok_or("persona inexistente")?;
        let context = if persona.context(context).is_some() {
            context
        } else {
            MAIN_CONTEXT_ID
        };
        log::info!(
            "contextos de la persona: {}; ventana del contexto {context}",
            persona.contexts.len()
        );
        let root = &self.root;
        let persona_dir = root.persona_dir(&persona.id);
        let private = self.private;
        let restore_others = restore_others && private.is_none();
        let mut context_lock = context_lock;
        if context_lock.is_none() && private.is_none() {
            let name = context_window::lock_name(context);
            match instance::claim_named(&persona_dir, &name) {
                Ok(instance::Claim::First(lock)) => context_lock = Some(lock),
                Ok(instance::Claim::Running) => {
                    log::info!("la ventana de este contexto ya está abierta: se le entrega");
                    let _ = instance::hand_off_named(&persona_dir, &name, &urls);
                    return Ok(None);
                }
                Err(err) => log::warn!("no se pudo comprobar la ventana del contexto: {err}"),
            }
        }
        if let Some(lock) = context_lock.as_mut() {
            lock.publish(self.window.instance_handle());
        }
        if private.is_none() {
            purge_deleted_profiles(&persona_dir, &persona, context);
        }
        let webview_data = root.persona_webview_dir(&persona.id);
        fs::create_dir_all(&webview_data)?;
        // El entorno de WebView2 no se espera aquí: la ventana ya salió y `App` lo pide al
        // arrancar; las vistas se crean cuando llegue.

        let session_path = context_window::session_path(&persona_dir, context);
        // La ventana privada no reabre nada: empieza siempre vacía.
        let mut session = if private.is_some() {
            None
        } else {
            session_file::load(&session_path)
        };
        if let Some(set) = session.as_mut() {
            if context == MAIN_CONTEXT_ID {
                // Una pestaña de un contexto que ya no existe vuelve al principal.
                for tab in set.windows.iter_mut().flat_map(|w| w.tabs.iter_mut()) {
                    if persona.context(tab.context).is_none() {
                        tab.context = MAIN_CONTEXT_ID;
                    }
                }
                // Sesión de antes de las ventanas por contexto: cada contexto se lleva lo suyo.
                // Se guarda ya, para que no se reparta otra vez.
                let mut split = false;
                for window in &mut set.windows {
                    split |= context_window::split_legacy(window, &persona_dir, |c| {
                        persona.context(c).is_some()
                    });
                }
                if split
                    && let Err(err) = session_file::save_blocking(&session_path, &set.to_text())
                {
                    log::warn!("no se pudo guardar la sesión separada: {err}");
                }
            } else {
                for tab in set.windows.iter_mut().flat_map(|w| w.tabs.iter_mut()) {
                    tab.context = context;
                }
            }
        }
        if context != MAIN_CONTEXT_ID && private.is_none() {
            context_window::mark_open(&persona_dir, context, true);
        }

        let window = &self.window;
        let app = Rc::new(RefCell::new(App::new(
            Rc::clone(window),
            self.engine_args,
            self.mailbox.clone(),
            AppPersona {
                paths: AppPaths {
                    session: session_path,
                    settings: self.settings_path,
                    persona_settings: settings::path_in(&persona_dir),
                    // La base de la ventana privada vive en memoria: nada de lo navegado
                    // llega al disco.
                    store: if private.is_some() {
                        PathBuf::from(store_worker::IN_MEMORY)
                    } else {
                        store_worker::path_for(&persona_dir, context, MAIN_CONTEXT_ID)
                    },
                    webview_data,
                    internal_pages: self.internal_pages,
                },
                registry,
                id: persona.id.clone(),
                root: root.clone(),
                dir: persona_dir.clone(),
                context,
                lock: context_lock,
                private,
            },
            self.settings,
            self.shield_updates,
            ShieldRefresh {
                every: if private.is_some() {
                    PRIVATE_LIST_AGE
                } else {
                    SHIELD_MAX_AGE
                },
                start: Box::new({
                    let dir = self.shield_dir.clone();
                    let waker = window.waker();
                    move || {
                        if private.is_some() {
                            // Canal cerrado: no hay nada que instalar.
                            return std::sync::mpsc::channel().1;
                        }
                        tn_shield::start_refresh(
                            dir.clone(),
                            tn_shield::default_lists(),
                            SHIELD_MAX_AGE,
                            move || waker.wake(),
                        )
                    }
                }),
            },
        )));
        {
            let mut app = app.borrow_mut();
            app.set_window_factory(self.new_window);
            app.set_main_lock(self.main_lock);
            if let Some(events) = self.tor_events {
                app.set_tor_events(events);
            }
        }
        // Cifra del arranque (R3): cuánto tarda en pedirse el motor desde que empezó `main`.
        log::info!(
            "arranque: ventana mostrada y motor pedido a los {} ms",
            self.process_start.elapsed().as_millis()
        );
        app.borrow_mut().start(session, urls);
        // Un despertar que llegó durante el arranque (aplicación ocupada) no queda perdido.
        self.mailbox.settle();
        if restore_others && context == MAIN_CONTEXT_ID {
            for other in
                persona.contexts.iter().map(|c| c.id).filter(|&c| {
                    c != MAIN_CONTEXT_ID && context_window::marked_open(&persona_dir, c)
                })
            {
                context_window::open_window(
                    persona_dir.clone(),
                    persona.id.clone(),
                    other,
                    persona.has_password(),
                    true,
                    None,
                );
            }
        }
        Ok(Some(app))
    }
}

/// Abre la persona y atiende el bucle de mensajes hasta cerrar. Devuelve el código de salida y
/// los procesos del motor que quedaban (la ventana privada espera a que terminen para borrar su
/// carpeta). `shared` es la carpeta de datos de siempre: de ahí salen las páginas internas y las
/// listas del escudo aunque `root` sea la carpeta temporal de una ventana privada.
#[allow(clippy::too_many_arguments)]
fn run(
    root: &DataRoot,
    shared: &DataRoot,
    registry: Registry,
    urls: Vec<String>,
    lock: Option<InstanceLock>,
    target: Option<(Target, Option<InstanceLock>)>,
    private: Option<PrivateKind>,
    tor: Option<(u16, Receiver<tor::TorStatus>)>,
    process_start: std::time::Instant,
) -> Result<(i32, Vec<u32>), Box<dyn Error>> {
    tn_shell::enable_dpi_awareness();
    tn_webview::init_com()?;

    let window = Rc::new(Window::create(WINDOW_TITLE)?);
    // Ajustes del equipo. Tema: el que eligió el usuario; si nunca eligió, el de Windows. La
    // ventana privada va siempre en oscuro: se distingue de un vistazo.
    let settings_path = settings::path_in(root.path());
    let app_settings = settings::load_app(&settings_path);
    let theme = if private.is_some() {
        tn_shell::Theme::Dark
    } else {
        app_settings.theme.unwrap_or_else(tn_shell::system_theme)
    };
    window.set_theme(theme, false);

    // Páginas internas: sin ellas el navegador funciona, pero la pestaña nueva queda vacía.
    let internal_pages = shared.internal_pages_dir();
    if let Err(err) = tn_pages::materialize(&internal_pages) {
        log::error!("no se pudieron preparar las páginas internas: {err}");
    }

    // Escudo: las listas se leen y se compilan en otro hilo; mientras tanto se navega sin
    // bloqueo. Cada resultado despierta la ventana y el controlador lo instala.
    let waker = window.waker();
    // La ventana privada usa solo las listas que ya hay en disco: no sale a la red por ellas.
    let shield_updates = if private.is_some() {
        tn_shield::start_loading_offline(
            shared.shield_dir(),
            tn_shield::default_lists(),
            move || waker.wake(),
        )
    } else {
        tn_shield::start_loading(
            shared.shield_dir(),
            tn_shield::default_lists(),
            SHIELD_MAX_AGE,
            move || waker.wake(),
        )
    };

    // Banderas del motor: las de Ajustes › Desarrollo (apagadas de fábrica) y, solo para
    // pruebas de medición, las de `TECNONAV_MOTOR_ARGS`. Sin ninguna, el motor arranca como
    // siempre. Se registra cuántos argumentos hay, nunca su texto (llevan sitios).
    let engine_args = [
        app_settings.dev.engine_arguments(),
        env::var("TECNONAV_MOTOR_ARGS").unwrap_or_default(),
    ]
    .iter()
    .map(|args| args.trim())
    .filter(|args| !args.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    // Ventana con Tor: todo el motor sale por el SOCKS de Tor (WebRTC y predicción de red:
    // `tor::seed_engine_prefs`), y solo con esa bandera: ni las de Desarrollo ni las de pruebas,
    // que podrían cambiar el proxy.
    let (engine_args, tor_events) = match tor {
        Some((port, events)) => (tor::engine_args(port), Some(events)),
        None => (engine_args, None),
    };
    log::info!(
        "argumentos del motor: {}",
        engine_args.split_whitespace().count()
    );

    // Personas y contextos. Con una sola persona sin clave se entra directo; si no, el
    // selector pregunta antes de crear el entorno de WebView2 de nadie. La ventana de un
    // contexto pedida por otra ventana tampoco pregunta: esa persona ya entró.
    let mailbox = Mailbox::new();
    let app: Rc<RefCell<Option<Rc<RefCell<App>>>>> = Rc::new(RefCell::new(None));
    let main_lock = Rc::new(RefCell::new(lock));
    let launch = Launch {
        root: root.clone(),
        window: Rc::clone(&window),
        mailbox: mailbox.clone(),
        new_window: new_window_factory(&app, &mailbox),
        main_lock: Rc::clone(&main_lock),
        settings_path,
        settings: app_settings,
        internal_pages,
        engine_args,
        shield_updates,
        process_start,
        private,
        tor_events,
        shield_dir: shared.shield_dir(),
    };
    let gate: Rc<RefCell<Option<Gate>>> = Rc::new(RefCell::new(None));
    let pending_launch = Rc::new(RefCell::new(Some(launch)));
    let app_ready = Rc::new(Cell::new(false));

    window.set_event_handler({
        let app = Rc::clone(&app);
        let gate = Rc::clone(&gate);
        let pending_launch = Rc::clone(&pending_launch);
        let app_ready = Rc::clone(&app_ready);
        let mailbox = mailbox.clone();
        let window = Rc::downgrade(&window);
        move |event| {
            if !app_ready.get() {
                // Selector de persona a la vista: los eventos son suyos.
                let Some(window) = window.upgrade() else {
                    return;
                };
                // Otra instancia pidió cerrar: con el selector a la vista no hay sesión que
                // guardar.
                if event == ShellEvent::CloseAllRequested {
                    window.close();
                    return;
                }
                let step = match gate.borrow_mut().as_mut() {
                    Some(gate) => gate.on_event(&window, event),
                    None => GateStep::Wait,
                };
                if let GateStep::Open {
                    registry,
                    id,
                    handoff,
                } = step
                {
                    gate.borrow_mut().take();
                    window.hide_persona_gate();
                    let Some(launch) = pending_launch.borrow_mut().take() else {
                        return;
                    };
                    match launch.open(registry, id, Vec::new(), MAIN_CONTEXT_ID, None, true) {
                        Ok(None) => window.close(),
                        Ok(Some(opened)) => {
                            *app.borrow_mut() = Some(opened);
                            app_ready.set(true);
                            if !handoff.is_empty() {
                                mailbox.post(AppEvent::In(
                                    FIRST_WINDOW,
                                    Box::new(AppEvent::Shell(ShellEvent::OpenRequested(handoff))),
                                ));
                            }
                        }
                        Err(err) => {
                            log::error!("no se pudo abrir la persona elegida: {err}");
                            window.close();
                        }
                    }
                }
                return;
            }
            match event {
                // El controlador atiende la cola solo aquí, desde el bucle de mensajes.
                ShellEvent::Wake => wake_app(&app, &mailbox),
                other => post_from_window(&mailbox, FIRST_WINDOW, other),
            }
        }
    });
    window.set_key_handler({
        let mailbox = mailbox.clone();
        let app_ready = Rc::clone(&app_ready);
        move |key| {
            // Con el selector a la vista no hay pestañas: ningún atajo del navegador.
            if !app_ready.get() {
                return false;
            }
            match shortcuts::command_for(key.virtual_key, key.ctrl, key.shift, key.alt) {
                Some(command) => {
                    mailbox.post(AppEvent::In(
                        FIRST_WINDOW,
                        Box::new(AppEvent::Command(command)),
                    ));
                    true
                }
                None => false,
            }
        }
    });

    let needs_gate = private.is_none() && target.is_none() && persona_gate::needed(&registry);
    if needs_gate {
        *gate.borrow_mut() = Some(Gate::show(&window, registry.clone()));
    }
    // La ventana se muestra antes de pedir el entorno: la persona ve la interfaz de inmediato.
    // Pedirlo antes del primer dibujo (R3) se midió el 2026-11-24: el motor sube igual (unos
    // 260 ms, casi todo suyo) y la ventana sale 6 ms después.
    window.show();
    // Después de mostrar la ventana: anotarla en el candado no retrasa lo que la persona ve. Una
    // segunda instancia que llegue antes reintenta unos milisegundos.
    if let Some(lock) = main_lock.borrow_mut().as_mut() {
        lock.publish(window.instance_handle());
    }
    if !needs_gate {
        let launch = pending_launch
            .borrow_mut()
            .take()
            .ok_or("arranque repetido")?;
        let opened = match target {
            Some((target, context_lock)) => launch.open(
                registry,
                target.persona,
                urls,
                target.context,
                context_lock,
                false,
            )?,
            None => {
                // Una sola persona sin clave: la predeterminada o, si el archivo no la tiene, la
                // primera.
                let default_id = PersonaId::default_persona();
                let id = registry
                    .persona(&default_id)
                    .or_else(|| registry.personas().first())
                    .map(|p| p.id.clone())
                    .ok_or("no hay personas")?;
                launch.open(registry, id, urls, MAIN_CONTEXT_ID, None, true)?
            }
        };
        match opened {
            Some(opened) => {
                *app.borrow_mut() = Some(opened);
                app_ready.set(true);
            }
            None => window.close(),
        }
    } else if !urls.is_empty() {
        // Direcciones de la línea de órdenes: se abren cuando haya persona.
        if let Some(gate) = gate.borrow_mut().as_mut() {
            gate.on_event(&window, ShellEvent::OpenRequested(urls));
        }
    }

    let code = tn_shell::run_message_loop();
    // Si se cerró con el selector a la vista, no hubo persona que cerrar.
    let opened = app.borrow_mut().take();
    let mut relaunch = None;
    let mut engines = Vec::new();
    let startup_error = opened.and_then(|app| {
        let mut app = app.borrow_mut();
        engines = app.engine_process_ids();
        app.shutdown();
        relaunch = app.take_relaunch();
        app.take_startup_error()
    });
    // La ventana privada no se reabre: lo que se cambió en ella se va con su carpeta.
    if let Some(engines) = relaunch.filter(|_| private.is_none()) {
        relaunch_after(engines, &main_lock);
    }
    match startup_error {
        Some(err) => Err(err.into()),
        None => Ok((code, engines)),
    }
}

/// Ventana privada (`--privada`): su carpeta temporal, sin candados de instancia ni registro de
/// actividad; al cerrar se espera al motor y se borra todo (ver `private_window`).
fn run_private(
    real: &DataRoot,
    kind: PrivateKind,
    urls: Vec<String>,
    process_start: std::time::Instant,
) -> ExitCode {
    let private = match private_window::prepare(real) {
        Ok(private) => private,
        Err(err) => {
            eprintln!("No se pudo preparar la ventana privada: {err}");
            tn_shell::show_notice(
                WINDOW_TITLE,
                "No se pudo abrir la ventana privada. Intente de nuevo.",
            );
            return ExitCode::FAILURE;
        }
    };
    let root = private.root();
    // Ventana con Tor: Tor arranca antes que la ventana y conecta mientras ella se arma.
    let mut tor_process = None;
    let mut tor = None;
    if kind == PrivateKind::Tor {
        // Variables de WebView2 que reemplazan los argumentos del motor (y con ellos el proxy)
        // o su carpeta (y con ella las preferencias de abajo): con alguna puesta, no se abre.
        if tor::engine_overridden() {
            log::warn!("tor: variables de WebView2 que cambian el motor; no se abre");
            tn_shell::show_notice(
                WINDOW_TITLE,
                "No se puede abrir la ventana privada con Tor: hay una configuración de WebView2 \
                 en este equipo que cambia cómo sale el navegador a internet.",
            );
            private_window::finish(private, &[]);
            return ExitCode::FAILURE;
        }
        // WebRTC solo por el proxy. Sin esto el sitio vería la IP: no se abre la ventana.
        let webview = root.persona_webview_dir(&PersonaId::default_persona());
        if let Err(err) = tor::seed_engine_prefs(&webview) {
            log::warn!(
                "tor: no se pudieron poner las preferencias del motor ({:?})",
                err.kind()
            );
            tn_shell::show_notice(
                WINDOW_TITLE,
                "No se pudo abrir la ventana privada con Tor. Intente de nuevo.",
            );
            private_window::finish(private, &[]);
            return ExitCode::FAILURE;
        }
        match tor::start(private.path()) {
            Ok(started) => {
                tor_process = Some(started.process);
                tor = Some((started.port, started.events));
            }
            Err(err) => {
                log::warn!("tor: no arrancó ({:?})", err.kind());
                let text = if err.kind() == std::io::ErrorKind::NotFound {
                    "Esta instalación de TECNO NAV no trae Tor. Instale la versión completa e \
                     intente de nuevo."
                } else {
                    "No se pudo abrir la ventana privada con Tor. Intente de nuevo."
                };
                tn_shell::show_notice(WINDOW_TITLE, text);
                private_window::finish(private, &[]);
                return ExitCode::FAILURE;
            }
        }
    }
    let registry = Registry::load(&root, store_worker::now_ms());
    let (code, engines) = match run(
        &root,
        real,
        registry,
        urls,
        None,
        None,
        Some(kind),
        tor,
        process_start,
    ) {
        Ok((code, engines)) => (ExitCode::from(u8::try_from(code).unwrap_or(1)), engines),
        Err(err) => {
            eprintln!("No se pudo iniciar la ventana privada: {err}");
            tn_shell::show_notice(
                WINDOW_TITLE,
                startup_failure_text(tn_webview::runtime_installed()),
            );
            (ExitCode::FAILURE, Vec::new())
        }
    };
    // Tor se apaga antes de borrar la carpeta: guarda su estado ahí.
    let tor_stopped = tor_process
        .as_mut()
        .is_some_and(tor::TorProcess::stopped_by_itself);
    drop(tor_process);
    private_window::finish(private, &engines);
    if tor_stopped {
        tn_shell::show_notice(
            WINDOW_TITLE,
            "Tor se detuvo y la ventana privada con Tor se cerró, para que los sitios no vean su \
             IP. Ábrala de nuevo con Alt+Shift+N.",
        );
    }
    code
}

/// Al cerrar normalmente: si hay una versión nueva lista y esta era la última ventana de
/// TECNO NAV, espera a que termine el motor (el instalador reemplaza archivos de la carpeta del
/// programa) y corre el instalador en silencio (ver `update`).
fn install_pending_update(root: &DataRoot, engines: Vec<u32>) {
    const ENGINE_EXIT: std::time::Duration = std::time::Duration::from_secs(10);
    let Some(dir) = update_allowed(root) else {
        return;
    };
    for pid in engines {
        if !tn_shell::wait_engine_exit(pid, ENGINE_EXIT) {
            log::warn!("actualización: el motor no terminó a tiempo; se instala la próxima vez");
            return;
        }
    }
    update::apply_if_ready(&dir, false);
}

/// Al abrir TECNO NAV: si quedó una versión lista sin instalar (Windows se apagó con el
/// navegador abierto, o nunca se cerró del todo), se instala ahora y el instalador lo vuelve a
/// abrir ya actualizado. Devuelve si arrancó el instalador (entonces esta ventana no se abre).
fn install_update_on_start(root: &DataRoot) -> bool {
    let Some(dir) = update_allowed(root) else {
        return false;
    };
    let started = update::apply_if_ready(&dir, true);
    if started {
        log::info!("actualización: se instala al abrir y TECNO NAV se vuelve a abrir solo");
    }
    started
}

/// Carpeta de la actualización si hay algo pendiente y se puede instalar: la opción está
/// encendida y Windows no se está apagando.
fn update_allowed(root: &DataRoot) -> Option<std::path::PathBuf> {
    let dir = update::dir_in(root.path());
    if !dir.join("estado.json").is_file() {
        return None;
    }
    // La persona pudo apagar la opción después de que se bajó la versión: entonces no se
    // instala (queda guardada por si la vuelve a encender).
    let enabled = settings::load_app(&settings::path_in(root.path()))
        .consent
        .is_some_and(|consent| consent.updates);
    if !enabled {
        log::info!("actualización: la opción está apagada; no se instala");
        return None;
    }
    if tn_shell::system_shutting_down() {
        log::info!("actualización: Windows se está apagando; se instala la próxima vez");
        return None;
    }
    Some(dir)
}

/// Carpetas de ventanas privadas que se cayeron: las borra un hilo de un solo uso (pueden pesar
/// lo que guardó el motor) que termina al acabar.
fn purge_private_leftovers(root: &DataRoot) {
    let root = root.clone();
    let spawned = std::thread::Builder::new()
        .name("borrar-privadas".to_owned())
        .spawn(move || private_window::purge_stale_in(&root));
    if let Err(err) = spawned {
        log::warn!("no se pudo arrancar el borrado de carpetas privadas: {err}");
    }
}

/// «Reiniciar ahora» de Ajustes › Desarrollo: con todo cerrado y la sesión guardada, espera a
/// que terminen los procesos del motor, suelta el candado de instancia y abre TECNO NAV otra
/// vez, que reabre la sesión con las banderas nuevas. Si algo falla queda en el registro: la
/// persona lo abre a mano.
fn relaunch_after(engines: Vec<u32>, main_lock: &Rc<RefCell<Option<InstanceLock>>>) {
    const ENGINE_EXIT: std::time::Duration = std::time::Duration::from_secs(10);
    for pid in engines {
        if !tn_shell::wait_engine_exit(pid, ENGINE_EXIT) {
            log::warn!("el motor no terminó a tiempo; se reinicia igual");
        }
    }
    drop(main_lock.borrow_mut().take());
    let started = env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
    match started {
        Ok(_) => log::info!("TECNO NAV se abrió otra vez para aplicar las banderas del motor"),
        Err(err) => log::warn!("no se pudo abrir TECNO NAV otra vez: {err}"),
    }
}

/// Número de la primera ventana del perfil (las demás las numera `App`).
const FIRST_WINDOW: WinId = 0;

/// El controlador atiende la cola solo desde el bucle de mensajes, con cualquier ventana viva
/// como puerta de entrada: es uno solo para todas.
fn wake_app(app: &Rc<RefCell<Option<Rc<RefCell<App>>>>>, mailbox: &Mailbox) {
    let app = app.borrow().clone();
    if let Some(app) = app {
        match app.try_borrow_mut() {
            Ok(mut app) => app.drain(),
            // Ocupada: descartar el despertar dejaría la cola sin atender.
            Err(_) => mailbox.rewake_busy(),
        }
    }
}

/// Deja en el buzón un evento de la ventana `win_id`. Al destruirse una ventana se pide además
/// un despertar nuevo: el que tuviera pendiente en su cola de mensajes se perdió con ella.
fn post_from_window(mailbox: &Mailbox, win_id: WinId, event: ShellEvent) {
    let destroyed = event == ShellEvent::Destroyed;
    mailbox.post(AppEvent::In(win_id, Box::new(AppEvent::Shell(event))));
    if destroyed {
        mailbox.rewake();
    }
}

/// Conecta una ventana del navegador (no la primera, que además atiende el selector de
/// persona) con el buzón de la aplicación: cada evento y cada atajo llevan su número de
/// ventana, y `App` los atiende con esa ventana como actual.
fn connect_window(
    window: &Window,
    win_id: WinId,
    app: &Rc<RefCell<Option<Rc<RefCell<App>>>>>,
    mailbox: &Mailbox,
) {
    window.set_event_handler({
        let app = Rc::clone(app);
        let mailbox = mailbox.clone();
        move |event| match event {
            ShellEvent::Wake => wake_app(&app, &mailbox),
            other => post_from_window(&mailbox, win_id, other),
        }
    });
    window.set_key_handler({
        let mailbox = mailbox.clone();
        move |key| match shortcuts::command_for(key.virtual_key, key.ctrl, key.shift, key.alt) {
            Some(command) => {
                mailbox.post(AppEvent::In(win_id, Box::new(AppEvent::Command(command))));
                true
            }
            None => false,
        }
    });
}

/// La fábrica de ventanas que recibe `App`: crea la ventana de Windows y la conecta.
fn new_window_factory(
    app: &Rc<RefCell<Option<Rc<RefCell<App>>>>>,
    mailbox: &Mailbox,
) -> WindowFactory {
    let app = Rc::clone(app);
    let mailbox = mailbox.clone();
    Box::new(move |win_id| {
        let window = Rc::new(Window::create(WINDOW_TITLE).map_err(|err| err.to_string())?);
        connect_window(&window, win_id, &app, &mailbox);
        Ok(window)
    })
}

/// Texto para la persona cuando TECNO NAV no pudo arrancar.
/// Perfiles borrados: sus datos se van del disco cuando no queda otra ventana de la persona
/// abierta, porque con otra abierta el motor de la persona sigue vivo y puede tener sus
/// archivos tomados. Se borra en un hilo de un solo uso (puede tardar) que termina al acabar;
/// lo que no se pudo se intenta la próxima vez.
fn purge_deleted_profiles(persona_dir: &Path, persona: &tn_profiles::Persona, own: u32) {
    let pending = context_window::pending_deleted(persona_dir);
    if pending.is_empty() {
        return;
    }
    let others_open = persona
        .contexts
        .iter()
        .map(|c| c.id)
        .chain(pending.iter().copied())
        .filter(|c| *c != own)
        .any(|c| instance::is_held(persona_dir, &context_window::lock_name(c)));
    if others_open {
        log::info!("perfiles borrados pendientes: se quitan cuando no quede otra ventana");
        return;
    }
    let dir = persona_dir.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("borrar-perfiles".to_owned())
        .spawn(move || {
            for context in pending {
                if context_window::purge_deleted(&dir, context) {
                    log::info!("datos de un perfil borrado quitados del disco");
                }
            }
        });
    if let Err(err) = spawned {
        log::warn!("no se pudo arrancar el borrado de perfiles: {err}");
    }
}

fn startup_failure_text(runtime_installed: bool) -> &'static str {
    if runtime_installed {
        "No se pudo iniciar TECNO NAV. Cierre el programa e intente de nuevo; si sigue igual, \
         avise a TECNOSOFTT."
    } else {
        "TECNO NAV necesita el motor de páginas WebView2 de Microsoft y no lo encontró en este \
         equipo. Instálelo desde https://developer.microsoft.com/microsoft-edge/webview2/ \
         (Evergreen Bootstrapper) y vuelva a abrir TECNO NAV."
    }
}

#[cfg(test)]
mod startup_tests {
    use super::startup_failure_text;

    #[test]
    fn the_startup_notice_says_what_to_do() {
        assert!(startup_failure_text(false).contains("WebView2"));
        assert!(startup_failure_text(false).contains("https://developer.microsoft.com/"));
        assert!(!startup_failure_text(true).contains("WebView2"));
        assert!(startup_failure_text(true).contains("TECNOSOFTT"));
    }
}
