//! Buscar en la página con la API `Find` del motor (`ICoreWebView2_28`).
//!
//! La ventana de búsqueda de Edge siempre queda suprimida (`SuppressDefaultFindDialog`): la barra
//! es de la aplicación y recibe la cantidad de coincidencias y la activa por eventos
//! ([`crate::UiEvent::FindMatchCount`], [`crate::UiEvent::FindActiveIndex`]). Los manejadores del
//! motor se registran la primera vez que se busca (nada corre en una vista que nunca busca) y se
//! quitan al cerrar la vista.
//!
//! El texto buscado nunca va a registros.

use std::{cell::RefCell, rc::Rc};

use webview2_com::{
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2_28, ICoreWebView2Environment, ICoreWebView2Environment15,
        ICoreWebView2Find,
    },
};
use windows::core::{HSTRING, Interface};

use crate::{Error, Result, Shared, UiEvent};

/// Tope de caracteres del texto buscado.
pub const FIND_TERM_LIMIT: usize = 512;

/// Objeto `Find` del motor y los manejadores registrados en él.
pub(crate) struct Hooks {
    find: ICoreWebView2Find,
    count_token: i64,
    index_token: i64,
}

/// Estado de la búsqueda de una vista.
#[derive(Default)]
pub(crate) struct FindState {
    hooks: RefCell<Option<Hooks>>,
}

impl FindState {
    /// Quita los manejadores (al cerrar la vista) para romper el ciclo con `Shared`.
    pub(crate) fn clear(&self) {
        if let Some(hooks) = self.hooks.borrow_mut().take() {
            // SAFETY: objeto COM válido en su hilo; quitar un manejador ya quitado da error.
            unsafe {
                let _ = hooks.find.remove_MatchCountChanged(hooks.count_token);
                let _ = hooks.find.remove_ActiveMatchIndexChanged(hooks.index_token);
            }
        }
    }
}

/// El objeto `Find` de la vista, registrando los eventos la primera vez.
fn find_object(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<ICoreWebView2Find> {
    if let Some(hooks) = shared.find.hooks.borrow().as_ref() {
        return Ok(hooks.find.clone());
    }
    let core28 = core.cast::<ICoreWebView2_28>()?;
    // SAFETY: interfaz COM válida usada en su hilo.
    let find = unsafe { core28.Find() }?;
    let s = shared.clone();
    let on_count = FindMatchCountChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(find) = sender {
            let mut count = 0i32;
            // SAFETY: `sender` es la interfaz que dispara el evento, en su hilo.
            if unsafe { find.MatchCount(&mut count) }.is_ok() {
                let _ = s.ui.with(|h| h(UiEvent::FindMatchCount(count)));
            }
        }
        Ok(())
    }));
    let s = shared.clone();
    let on_index = FindActiveMatchIndexChangedEventHandler::create(Box::new(move |sender, _| {
        if let Some(find) = sender {
            let mut index = 0i32;
            // SAFETY: igual que arriba.
            if unsafe { find.ActiveMatchIndex(&mut index) }.is_ok() {
                let _ = s.ui.with(|h| h(UiEvent::FindActiveIndex(index)));
            }
        }
        Ok(())
    }));
    let (mut count_token, mut index_token) = (0i64, 0i64);
    // SAFETY: objeto y manejadores válidos; los tokens permiten quitarlos al cerrar la vista.
    unsafe {
        find.add_MatchCountChanged(&on_count, &mut count_token)?;
        find.add_ActiveMatchIndexChanged(&on_index, &mut index_token)?;
    }
    *shared.find.hooks.borrow_mut() = Some(Hooks {
        find: find.clone(),
        count_token,
        index_token,
    });
    Ok(find)
}

/// Empieza (o reemplaza) la búsqueda. Texto vacío = `find_stop`.
pub(crate) fn start(
    core: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    shared: &Rc<Shared>,
    text: &str,
    match_case: bool,
    whole_word: bool,
) -> Result<()> {
    if text.is_empty() {
        return stop(shared);
    }
    if text.chars().count() > FIND_TERM_LIMIT {
        return Err(Error::InvalidArgument("texto de búsqueda demasiado largo"));
    }
    let find = find_object(core, shared)?;
    let env15: ICoreWebView2Environment15 = environment.cast()?;
    // SAFETY: interfaz COM válida usada en su hilo; crea un objeto de opciones nuevo.
    let options = unsafe { env15.CreateFindOptions() }?;
    // SAFETY: `options` válido en su hilo; el texto vive durante la llamada y el motor lo copia.
    unsafe {
        options.SetFindTerm(&HSTRING::from(text))?;
        options.SetIsCaseSensitive(match_case)?;
        options.SetShouldMatchWord(whole_word)?;
        options.SetShouldHighlightAllMatches(true)?;
        options.SetSuppressDefaultFindDialog(true)?;
    }
    let handler = FindStartCompletedHandler::create(Box::new(|code| {
        if let Err(err) = code {
            log::warn!("la búsqueda no pudo empezar: {err}");
        }
        Ok(())
    }));
    // SAFETY: objeto, opciones y manejador válidos; el manejador vive hasta que WebView2 lo
    // invoque.
    unsafe { find.Start(&options, &handler) }?;
    Ok(())
}

/// Siguiente coincidencia.
pub(crate) fn next(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    let find = find_object(core, shared)?;
    // SAFETY: objeto COM válido usado en su hilo.
    unsafe { find.FindNext() }?;
    Ok(())
}

/// Coincidencia anterior.
pub(crate) fn previous(core: &ICoreWebView2, shared: &Rc<Shared>) -> Result<()> {
    let find = find_object(core, shared)?;
    // SAFETY: objeto COM válido usado en su hilo.
    unsafe { find.FindPrevious() }?;
    Ok(())
}

/// Termina la búsqueda y quita el resaltado. Sin búsqueda previa no hace nada.
pub(crate) fn stop(shared: &Rc<Shared>) -> Result<()> {
    let find = shared.find.hooks.borrow().as_ref().map(|h| h.find.clone());
    if let Some(find) = find {
        // SAFETY: objeto COM válido usado en su hilo.
        unsafe { find.Stop() }?;
    }
    Ok(())
}
