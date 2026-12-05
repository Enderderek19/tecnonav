# Una descarga de una pestaña cerrada sale «Falló» aunque el archivo está completo

## Síntoma

Al bajar una plantilla de Excel de Hik-Connect, el panel de descargas decía «Falló: se cerró antes de terminar». Lo reportó el dueño el 2026-12-02, con la 1.12.5. En la base (`downloads`) la fila quedaba con estado 2 (falló) y pocos bytes. El archivo sí estaba completo en la carpeta de descargas. Pasaba igual si la persona cerraba la pestaña con Ctrl+W a mitad de la descarga.

## Causa

Hay sitios que abren una ventana emergente solo para bajar un archivo y la cierran enseguida, ya sea la página que la abrió (`w.close()`) o la emergente misma (`window.close()`). TECNO NAV atiende `WindowCloseRequested` cerrando la pestaña: `close_tab` llama a `forget_tab`, que suelta la vista (`controller.Close()`) y marca como `DownloadFailure::Closed` lo que seguía vivo en la lista (`Downloads::tab_closed`).

WebView2 termina el archivo aunque la vista se cierre. Pero sin vista no llega ningún aviso de su `ICoreWebView2DownloadOperation`. Así, el panel y la base se quedaban con «Falló», y pausar o cancelar desde el panel no hacía nada.

## Solución

En `crates/tn-app/src/app/descargas_flow.rs`, `App::keep_downloading` corre en `close_tab` antes de `forget_tab`. Si la pestaña tiene descargas bajando o en pausa, saca su vista de `slots`, la oculta, la silencia, le pone memoria baja y la guarda en `Downloads::kept`. Desde ahí:

- `forget_downloads_of` no marca nada como interrumpido si la vista sigue.
- Los avisos de esa vista van a la ventana que la guarda (`window_keeping_downloads_of`, en `ventanas_flow.rs`).
- Con el último avance final de la pestaña, `release_idle_view` devuelve la vista y se suelta.
- `control_download` busca la vista también en `kept`, así que pausar, reanudar y cancelar funcionan.
- Una descarga nueva que pida una pestaña ya cerrada se cancela.
- Si se cierra la ventana o muere el motor, `release_kept_downloads` suelta esas vistas y anota sus descargas como interrumpidas.

La vista oculta no se navega a `about:blank`, por dos razones: la página podría abrir un diálogo «¿salir del sitio?», y un archivo `blob:` a medio bajar podría perderse.

## Caso parecido: la pestaña descartada por memoria

Lo mismo pasaba sin cerrar nada: con más de 6 pestañas vivas, o tras 30 minutos oculta, la política de memoria descartaba la pestaña (`discard_tab` suelta la vista) aunque estuviera bajando algo. Desde la 1.13.1, `memory_infos` en `crates/tn-app/src/app.rs` la marca como protegida si `Downloads::has_live` dice que tiene descargas bajando o en pausa, igual que una pestaña que suena.

## Cómo detectarlo antes

- Prueba: `solo_lo_que_baja_o_esta_en_pausa_retiene_la_vista_de_una_pestana_cerrada`, en `descargas_flow.rs`.
- En el escritorio aparte, servir en 127.0.0.1 un archivo que tarde unos 8 s, con `Content-Disposition: attachment`, y probar tres casos:
  - una emergente que la página cierra a los 2 s;
  - una emergente que se cierra sola a los 2 s;
  - Ctrl+W a mitad de la descarga.

  Las tres filas de `downloads` deben quedar con estado 0 y los bytes completos. El registro debe decir «pestaña cerrada con descargas en curso» y luego «terminaron las descargas de una pestaña cerrada».
