//! Íconos de las páginas internas en la franja de pestañas, desde archivo.
//!
//! El de la nueva pestaña es el de la aplicación; los demás son de línea, en un teal que se lee
//! igual en claro y en oscuro.

use std::{cell::RefCell, rc::Rc};

use tn_pages::InternalPage;

/// Archivo del ícono de una página interna. La de aviso no lleva: su pestaña es la de un sitio.
fn bytes(page: InternalPage) -> Option<&'static [u8]> {
    macro_rules! icono {
        ($ruta:literal) => {
            Some(include_bytes!(concat!("../../../assets/icono/", $ruta)).as_slice())
        };
    }
    match page {
        // La de elegir perfil lleva el de la aplicación, como la nueva pestaña.
        InternalPage::NewTab | InternalPage::Consent | InternalPage::Profiles => {
            icono!("windows/tecnonav-32.png")
        }
        InternalPage::History => icono!("paginas/historial.png"),
        InternalPage::Bookmarks => icono!("paginas/marcadores.png"),
        InternalPage::Downloads => icono!("paginas/descargas.png"),
        InternalPage::Passwords => icono!("paginas/contrasenas.png"),
        InternalPage::Import => icono!("paginas/importar.png"),
        InternalPage::Settings => icono!("paginas/ajustes.png"),
        InternalPage::Help => icono!("paginas/ayuda.png"),
        InternalPage::Warning => None,
    }
}

thread_local! {
    /// Una sola copia por página: todas sus pestañas comparten el mismo mapa de bits.
    static SHARED: RefCell<Vec<(InternalPage, Rc<[u8]>)>> = const { RefCell::new(Vec::new()) };
}

/// Ícono de la página interna, para la pestaña que la muestra.
pub fn icon(page: InternalPage) -> Option<Rc<[u8]>> {
    let bytes = bytes(page)?;
    SHARED.with(|shared| {
        let mut shared = shared.borrow_mut();
        if let Some((_, icon)) = shared.iter().find(|(p, _)| *p == page) {
            return Some(Rc::clone(icon));
        }
        let icon: Rc<[u8]> = Rc::from(bytes);
        shared.push((page, Rc::clone(&icon)));
        Some(icon)
    })
}

/// ¿Es uno de estos íconos (y no el de un sitio)?
pub fn is_own(icon: &Rc<[u8]>) -> bool {
    SHARED.with(|shared| shared.borrow().iter().any(|(_, own)| Rc::ptr_eq(own, icon)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [InternalPage; 10] = [
        InternalPage::NewTab,
        InternalPage::Consent,
        InternalPage::Profiles,
        InternalPage::History,
        InternalPage::Bookmarks,
        InternalPage::Downloads,
        InternalPage::Passwords,
        InternalPage::Import,
        InternalPage::Settings,
        InternalPage::Help,
    ];

    #[test]
    fn every_page_has_a_png_of_its_own_file() {
        for page in ALL {
            let icon = icon(page).expect("tiene ícono");
            assert!(icon.starts_with(b"\x89PNG"), "{page:?}");
        }
        assert!(icon(InternalPage::Warning).is_none());
    }

    #[test]
    fn the_same_page_shares_one_copy_and_is_told_apart_from_a_site() {
        let a = icon(InternalPage::History).expect("tiene ícono");
        let b = icon(InternalPage::History).expect("tiene ícono");
        assert!(Rc::ptr_eq(&a, &b));
        assert!(is_own(&a));
        assert!(!is_own(&Rc::from(a.to_vec())));
    }
}
