# El origen de un mundo aislado puede ser el del documento anterior

## Síntoma

El vigilante de acceso (G12) no ofrecía guardar en algunas páginas. En el registro: `vigilante de acceso: aviso descartado (origen sin verificar)`. Siempre tras pasar de un subdominio a otro del mismo sitio en la misma pestaña (`a.ejemplo.com` a `b.ejemplo.com`); en sitios distintos no pasaba.

## Causa

1. `Page.createIsolatedWorld` guarda los mundos por nombre y por marco. Si la navegación reutiliza el marco (mismo sitio, mismo proceso), el mundo del mismo nombre conserva el origen de seguridad del **primer** documento. `Runtime.executionContextCreated` informa ese origen viejo, así que compararlo con el del árbol de marcos falla aunque todo esté bien.
2. Primer arreglo, peor: un mundo con nombre nuevo por cada origen. El motor recrea en **cada** documento un contexto por cada nombre usado alguna vez en ese marco. Con el tope de 8 contextos recordados, el bueno salía de la lista: 15 de 15 capturas en sitios nuevos y 1 de 10 al volver a uno.
3. Con un solo mundo quedaba otra pérdida (1 de 27): al enviar el formulario se volvía a pedir `Page.getFrameTree`, y si el servidor respondía rápido la respuesta llegaba ya con el documento siguiente.

## Solución

`crates/tn-webview/src/watch.rs`: un solo mundo (`tn-vigilante`) y el origen se ata al contexto **al instalar** el guion:

- se toma el origen del marco principal de `Page.getFrameTree` (seguro y sin error de certificado);
- la expresión que instala el guion empieza con `self.origin!=="<ese origen>"?0:`. `self.origin` es el origen real del documento, no el del mundo, y es `null` con `sandbox`;
- cada aviso debe venir de ese contexto, vivo y en el marco principal. Un contexto es de un solo documento y muere con él, así que el origen no puede cambiar; no hace falta volver a preguntar, salvo para abrir el panel de cuentas (la página debe seguir ahí).

El nombre del enlace va en la marca `__tnVig`: un documento que vuelve de la caché de atrás y adelante con un enlace viejo se reinstala.

## Cómo detectarlo antes

- No usar el `origin` de `Runtime.executionContextCreated` de un mundo aislado para decisiones de seguridad ni de igualdad.
- Probar varios subdominios seguidos en la misma pestaña y repetir uno ya visitado, no solo sitios nuevos: `D:\TECNONAV-BUILD\auditoria-fable\g12\rep.ps1` (25 capturas, `sandbox` y volver atrás).
