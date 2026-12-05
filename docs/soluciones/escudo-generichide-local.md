# El filtro cosmético no oculta nada en 127.0.0.1 ni en localhost

## Síntoma

En una página de prueba servida desde `http://127.0.0.1:8765/`, una caja con `data-ad-module` seguía a la vista. El filtro de peticiones sí bloqueaba en esa misma página. Con `file://` tampoco se ocultaba nada.

## Causa

- `file://` se salta a propósito: `on_dom_ready` solo aplica el filtro cosmético a páginas `http` o `https` con host.
- EasyList trae excepciones `$generichide` para direcciones locales: `@@://127.0.0.1$generichide`, `localhost`, `10.0.0.` y `192.168.`. Con `generichide`, `adblock` 0.13.6 (`url_cosmetic_resources`) no devuelve los selectores genéricos. Solo quedan las reglas propias del sitio.

El comportamiento es correcto, y es el mismo que tienen uBlock y Brave.

## Solución

Para probar el filtro cosmético con listas reales, use un dominio falso que apunte a la máquina local:

```powershell
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--host-resolver-rules="MAP prueba-escudo.example 127.0.0.1"'
# servir D:\TECNONAV-BUILD\pruebas con un servidor TCP que acepte cualquier Host
# (HttpListener rechaza un Host que no esté registrado)
# abrir http://prueba-escudo.example:8765/cosmetico.html
Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
```

Quite la variable al terminar. No es un ajuste del producto.

## Cómo detectarlo antes

- La prueba `cosmetic_css_with_real_lists` de `tn-shield/src/engines.rs` consulta `https://noticias.example/x`, nunca una dirección local. Se corre con `TECNONAV_LISTAS` apuntando a una carpeta de listas.
- Si una prueba cosmética falla en local pero el bloqueo de peticiones funciona, revise primero las excepciones `$generichide` de la lista.
