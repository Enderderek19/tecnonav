# Neon frente a Supabase para la sincronización (Etapa 7) · 2026-12-05

Estudio hecho por un agente de investigación (solo lectura, fuentes oficiales vigentes al 2026-12-05). Decisión en `docs/decisiones.md` (2026-12-05): **Supabase en `us-east-1`**.

## Lo que ya tiene el repositorio y sirve

Ninguna de las dos opciones pide crates nuevos: `ureq` 3.5.2 (HTTPS), `serde_json`, `tungstenite` 0.29 (WebSocket, ya en `tn-push`), `chacha20poly1305`, `argon2`, `hkdf`, `sha2`, `zeroize`, `getrandom`, `base64` (en el `Cargo.lock`). DPAPI está en la función `Win32_Security_Cryptography` que ya usa `tn-shell`. El crate `postgrest` de Rust (2023, reqwest asíncrono) se descarta.

## Comparación

| Tema | Supabase | Neon |
|---|---|---|
| API sin servidor propio | PostgREST, Auth, Realtime y Storage por HTTPS desde `ureq` | Data API compatible con PostgREST; la documentación no dice si es GA |
| Llave en el binario | `sb_publishable_…`, hecha para exponerse en apps de escritorio; la protección es RLS | Sin llave pública: JWT de la persona o rol anónimo |
| Inicio de sesión | Código por correo (OTP), enlace mágico, OAuth; API HTTP documentada | Better Auth (GA) pensada para navegador con cookie; uso nativo sin documentar |
| Tokens | Acceso de 1 h; refresco de un solo uso que rota (un reuso fuera de 10 s revoca la sesión) | JWT de unos 15 min; renovación sin documentar |
| Correo de Auth incluido | 2 por hora: hace falta SMTP propio | 2 por hora: hace falta SMTP propio |
| Tiempo real | Realtime con RLS (Broadcast); latido cada 25 s | Beta, sin RLS, solo JS, protocolo inestable |
| Plan gratis | 500 MB, 50 000 MAU; se pausa tras una semana sin uso; sin copias | 1 GB, 100 CU-h al mes, 60 000 MAU; se apaga a los 5 min sin uso; 6 h de historial |
| Plan de pago | Pro desde 25 USD al mes, copias diarias de 7 días | Launch por uso, sin mínimo |
| Región para Colombia | `us-east-1`, `us-east-2`, `sa-east-1` | las mismas |
| DPA | En los términos, con cláusulas tipo | Anexo firmado por Databricks, Inc. |
| Salida del proveedor | `pg_dump` (Storage no entra en las copias) | `pg_dump`; los usuarios viven en la base |

Costos estimados (100 KB por persona con marcadores y ajustes, 10 MB de salida al mes): 5 personas, 0 en los dos; 1 000 personas, unos 25 USD al mes en Supabase y 13 a 20 en Neon; 50 000 personas, de 75 a 140 USD al mes en Supabase (más 100 a 200 si todos quedan conectados a Realtime) y de 80 a 250 en Neon.

## Por qué Supabase

Tiene inicio de sesión por HTTP documentado para apps nativas, llave pública pensada para clientes, Realtime con RLS para una fase posterior y región en Estados Unidos, que la SIC reconoce como país con nivel adecuado (Circular Externa 005 de 2017). Neon sería más barato a escala media y no se pausa, pero su inicio de sesión está pensado para navegador y su tiempo real está en beta; queda como plan B porque la Data API tiene la misma forma.

Contras aceptados: pausa semanal y sin copias en el plan gratis (respaldo manual con `db dump` en el piloto; Pro antes de la salida pública), un proveedor de SMTP más, retiro de las llaves `anon` en 2027 (se usa `sb_publishable_` desde el inicio), Realtime caro a escala y con latido de 25 s (choca con la regla de no sondear: va con puerta).

## Diseño propuesto

- Inicio de sesión: código de 6 dígitos por correo, escrito en una página interna con CSP y puente estricto. Google queda para después (Google prohíbe la autorización dentro de una WebView propia).
- Token de refresco cifrado con DPAPI en la carpeta de la persona; lo renueva un solo hilo y se guarda de forma atómica antes de usarlo. Nunca en los registros.
- Registro cerrado (solo invitaciones) en la fase interna; tope de filas y bytes por persona.
- Cifrado de extremo a extremo: una llave de sincronización al azar cifra cada elemento (XChaCha20-Poly1305, con relleno por tramos); esa llave se envuelve con argon2id y se guarda en `sync.keyring`. El servidor ve el correo, la IP, las horas, el tipo de elemento y tamaños con relleno.
- Sincronización por eventos: al abrir, al cerrar (con tope), una sola espera de 2 a 5 s tras un cambio y al volver la ventana al frente con un mínimo entre intentos. Sin despertadores nuevos.
- Borrados como lápidas (`deleted`), no `DELETE`: Postgres Changes no aplica RLS a los borrados.

Esquema mínimo (esquema `sync`, RLS en todas las tablas):

```sql
create schema sync;
grant usage on schema sync to authenticated;

create table sync.keyring (
  user_id    uuid primary key default auth.uid() references auth.users(id) on delete cascade,
  wrapped    text not null check (length(wrapped) <= 2048),
  kdf        text not null check (length(kdf) <= 256),
  key_ver    int  not null default 1,
  updated_at timestamptz not null default now()
);

create table sync.devices (
  id         uuid primary key default gen_random_uuid(),
  user_id    uuid not null default auth.uid() references auth.users(id) on delete cascade,
  name_ct    text not null check (length(name_ct) <= 512),
  revoked    boolean not null default false,
  created_at timestamptz not null default now()
);

create sequence sync.rev_seq;
create table sync.items (
  user_id    uuid not null default auth.uid() references auth.users(id) on delete cascade,
  kind       smallint not null check (kind between 1 and 16),
  item_id    uuid not null,
  rev        bigint not null default nextval('sync.rev_seq'),
  device_id  uuid references sync.devices(id) on delete set null,
  deleted    boolean not null default false,
  ct         text check (length(ct) <= 16384),
  updated_at timestamptz not null default now(),
  primary key (user_id, kind, item_id),
  check (deleted or ct is not null)
);
create index items_pull on sync.items (user_id, rev);

create function sync.bump() returns trigger language plpgsql as $$
begin
  new.user_id := auth.uid();  new.rev := nextval('sync.rev_seq');  new.updated_at := now();
  return new;
end $$;
create trigger items_bump before insert or update on sync.items
  for each row execute function sync.bump();

alter table sync.keyring enable row level security;
alter table sync.devices enable row level security;
alter table sync.items   enable row level security;
create policy own on sync.keyring for all to authenticated
  using (user_id = (select auth.uid())) with check (user_id = (select auth.uid()));
create policy own on sync.devices for all to authenticated
  using (user_id = (select auth.uid())) with check (user_id = (select auth.uid()));
create policy own on sync.items for all to authenticated
  using (user_id = (select auth.uid()))
  with check (user_id = (select auth.uid()) and (device_id is null or exists (
    select 1 from sync.devices d where d.id = device_id
      and d.user_id = (select auth.uid()) and not d.revoked)));
revoke all on all tables in schema sync from anon, public;
grant select, insert, update on all tables in schema sync to authenticated;
grant usage on sequence sync.rev_seq to authenticated;
```

Bajar cambios: `GET /rest/v1/items?select=kind,item_id,rev,deleted,ct&rev=gt.<último>&order=rev.asc&limit=500`. Subir: `POST /rest/v1/items?on_conflict=user_id,kind,item_id` con `Prefer: resolution=merge-duplicates`.

Pendiente de diseño: cupo por persona (tabla de uso con trigger), purga de lápidas viejas con `pg_cron`, y que la secuencia global deja ver la actividad total (se cambia por una por persona si importa).

## Preguntas abiertas para el dueño

1. Qué entra en la primera versión: solo marcadores y ajustes, o también historial, pestañas o contraseñas.
2. La llave de sincronización se envuelve con la clave maestra o con un código de recuperación; se pide en cada arranque o queda guardada con DPAPI.
3. Basta sincronizar por eventos o hace falta tiempo real.
4. Proveedor de SMTP para los códigos (Amazon SES, Resend…), con su DPA.
5. Plan gratis para el piloto o Pro desde el inicio.
6. Quién firma como responsable ante la Ley 1581; revisión del DPA, el aviso de privacidad y el consentimiento con abogado.
7. Tope de datos y de equipos por persona; qué pasa con la cuenta si alguien deja de usar el producto.

## Sin confirmar

Si la Data API de Neon es GA; cómo usa Neon Auth un cliente que no es navegador; si Supabase acepta redirecciones a `http://127.0.0.1:*`; la lista vigente de países adecuados de la SIC (se leyó la de 2017); las fechas de caídas de 2026 (agregadores, salvo el postmortem de Supabase del 2026-02-12).
