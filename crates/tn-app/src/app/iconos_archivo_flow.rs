//! Iconos de Windows para los tipos de archivo de las descargas (panel y página).
//!
//! Se piden por tipo («pdf»), nunca por archivo, en un hilo de un disparo: Windows lee el
//! registro y el programa de cada tipo y eso puede tardar. Lo que llega se recuerda mientras
//! TECNO NAV esté abierto. Hasta entonces, el panel dibuja el icono de archivo de la marca y la
//! página deja el hueco.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, TryRecvError, channel},
};

use tn_pages::{FileTypeIcon, InternalPage, PageReply};
use tn_shell::FileIcon;
use tn_vault::base64;

use super::App;

/// Tipos que se recuerdan a la vez. Un sitio que invente extensiones no pasa de aquí.
const MAX_KINDS: usize = 64;

/// Lo que se sabe de los iconos. Uno para todas las ventanas.
#[derive(Default)]
pub(super) struct FileIcons {
    /// Por tipo; `None`: se pidió y Windows no lo dio, o aún no llega.
    known: HashMap<String, Option<FileIcon>>,
    /// Pedidos que esperan a que termine el hilo en marcha.
    waiting: Vec<String>,
    job: Option<Job>,
}

struct Job {
    kinds: Vec<String>,
    icons: Receiver<Vec<Option<FileIcon>>>,
}

impl FileIcons {
    /// Icono de un archivo por su nombre, si ya se sabe.
    pub(super) fn of(&self, file_name: &str) -> Option<FileIcon> {
        self.known
            .get(&tn_shell::file_kind(file_name))
            .cloned()
            .flatten()
    }

    /// Anota un tipo que falta. `true` si hay que pedirlo.
    fn want(&mut self, kind: &str) -> bool {
        if self.known.contains_key(kind) || self.known.len() >= MAX_KINDS {
            return false;
        }
        self.known.insert(kind.to_owned(), None);
        self.waiting.push(kind.to_owned());
        true
    }

    /// Guarda lo que llegó y devuelve los tipos que ya tienen icono.
    fn arrived(&mut self, kinds: Vec<String>, icons: Vec<Option<FileIcon>>) -> Vec<String> {
        let mut fresh = Vec::new();
        for (kind, icon) in kinds.into_iter().zip(icons) {
            if icon.is_some() {
                fresh.push(kind.clone());
            }
            self.known.insert(kind, icon);
        }
        fresh
    }

    /// Mensaje para la página con los iconos de esos tipos que ya se saben.
    fn reply<'a>(&self, kinds: impl Iterator<Item = &'a str>) -> Option<PageReply> {
        let iconos: Vec<FileTypeIcon> = kinds
            .filter_map(|kind| {
                let icon = self.known.get(kind)?.as_ref()?;
                Some(FileTypeIcon {
                    tipo: kind.to_owned(),
                    lado: icon.side(),
                    datos: base64::codificar(&icon.rgba()).to_string(),
                })
            })
            .collect();
        (!iconos.is_empty()).then_some(PageReply::FileIcons { iconos })
    }
}

impl App {
    /// Pide a Windows el icono de los tipos que aún no se conocen.
    pub(super) fn ask_file_icons<'a>(&mut self, kinds: impl Iterator<Item = &'a str>) {
        let mut asked = false;
        for kind in kinds {
            asked |= self.file_icons.want(kind);
        }
        if asked {
            self.start_file_icons();
        }
    }

    /// Arranca el hilo con lo que espera, si no hay otro en marcha.
    fn start_file_icons(&mut self) {
        if self.file_icons.job.is_some() || self.file_icons.waiting.is_empty() {
            return;
        }
        let kinds = std::mem::take(&mut self.file_icons.waiting);
        let asked = kinds.clone();
        let (tx, rx) = channel();
        let waker = self.waker;
        let spawned = std::thread::Builder::new()
            .name("iconos-de-archivo".into())
            .spawn(move || {
                // Si la aplicación ya se fue, nadie lo recoge: no importa.
                let _ = tx.send(tn_shell::file_icons(&asked));
                waker.wake();
            });
        match spawned {
            Ok(_) => self.file_icons.job = Some(Job { kinds, icons: rx }),
            Err(err) => log::warn!("no se pudo crear el hilo de los iconos de archivo: {err}"),
        }
    }

    /// Recoge los iconos que llegaron y pone al día los paneles y las páginas de descargas.
    pub(super) fn poll_file_icons(&mut self) {
        let Some(job) = &self.file_icons.job else {
            return;
        };
        let icons = match job.icons.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Vec::new(),
            Ok(icons) => icons,
        };
        let Some(job) = self.file_icons.job.take() else {
            return;
        };
        let fresh = self.file_icons.arrived(job.kinds, icons);
        self.start_file_icons();
        if fresh.is_empty() {
            return;
        }
        self.each_window(Self::refresh_downloads_if_icons);
        let Some(reply) = self.file_icons.reply(fresh.iter().map(String::as_str)) else {
            return;
        };
        for id in self.tabs_showing(InternalPage::Downloads) {
            self.page_replies
                .push((id, InternalPage::Downloads, reply.clone()));
        }
    }

    /// Una página de la lista de descargas va para una pestaña: los iconos de sus tipos. Los que
    /// falten se piden y llegan después.
    pub(super) fn file_icons_for(&mut self, reply: &PageReply) -> Option<PageReply> {
        let PageReply::Downloads { entradas, .. } = reply else {
            return None;
        };
        let mut kinds: Vec<&str> = entradas.iter().map(|row| row.tipo.as_str()).collect();
        kinds.sort_unstable();
        kinds.dedup();
        self.ask_file_icons(kinds.iter().copied());
        self.file_icons.reply(kinds.into_iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_tipo_se_pide_una_sola_vez_y_con_tope() {
        let mut icons = FileIcons::default();
        assert!(icons.want("pdf"));
        assert!(!icons.want("pdf"));
        assert_eq!(icons.waiting, ["pdf"]);
        for n in 0..200 {
            icons.want(&format!("t{n}"));
        }
        assert_eq!(icons.known.len(), MAX_KINDS);
        assert_eq!(icons.waiting.len(), MAX_KINDS);
    }

    #[test]
    fn lo_que_windows_no_da_no_se_vuelve_a_pedir_ni_va_a_la_pagina() {
        let mut icons = FileIcons::default();
        icons.want("raro");
        let fresh = icons.arrived(vec!["raro".to_owned()], vec![None]);
        assert!(fresh.is_empty());
        assert!(!icons.want("raro"));
        assert_eq!(icons.of("cosa.raro"), None);
        assert!(icons.reply(["raro", "pdf"].into_iter()).is_none());
        // El hilo se cayó sin responder: igual.
        assert!(icons.arrived(vec!["pdf".to_owned()], Vec::new()).is_empty());
    }

    #[test]
    fn el_icono_que_llega_vale_para_todos_los_archivos_de_su_tipo() {
        let kinds = vec!["txt".to_owned()];
        let found = tn_shell::file_icons(&kinds);
        let mut icons = FileIcons::default();
        icons.want("txt");
        assert_eq!(icons.arrived(kinds, found), ["txt"]);
        assert!(icons.of("Notas.TXT").is_some());
        assert_eq!(icons.of("Notas.TXT"), icons.of("otra.txt"));
        let Some(PageReply::FileIcons { iconos }) = icons.reply(["txt"].into_iter()) else {
            panic!("sin mensaje para la página");
        };
        let side = iconos[0].lado as usize;
        assert_eq!(iconos[0].tipo, "txt");
        assert_eq!(
            base64::decodificar(&iconos[0].datos).unwrap().len(),
            side * side * 4
        );
    }
}
