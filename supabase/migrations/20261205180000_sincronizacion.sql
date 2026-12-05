-- TECNO NAV · Etapa 7 · sincronización de marcadores y ajustes (2026-12-05).
-- Decisión y diseño: docs/decisiones.md (2026-12-05) y docs/sincronizacion/.
--
-- El servidor solo guarda blobs cifrados en el equipo de la persona (XChaCha20-Poly1305 con una
-- llave de sincronización que nunca sale sin envolver). RLS en todas las tablas: cada persona ve
-- y escribe solo lo suyo. El rol anon (la llave pública) no tiene ningún permiso. Nada se borra
-- con DELETE: los borrados son lápidas (deleted = true); la cuenta borrada se lleva todo en
-- cascada.

-- Llave de sincronización envuelta (argon2id sobre el código de recuperación de la persona).
create table public.sync_keyring (
  user_id    uuid primary key default auth.uid() references auth.users (id) on delete cascade,
  wrapped    text not null check (length(wrapped) <= 2048),
  kdf        text not null check (length(kdf) <= 256),
  key_ver    integer not null default 1 check (key_ver between 1 and 1000),
  updated_at timestamptz not null default now()
);

-- Equipos de la persona (nombre cifrado). Uno revocado ya no puede escribir.
create table public.sync_devices (
  id         uuid primary key default gen_random_uuid(),
  user_id    uuid not null default auth.uid() references auth.users (id) on delete cascade,
  name_ct    text not null check (length(name_ct) <= 512),
  revoked    boolean not null default false,
  created_at timestamptz not null default now()
);
create index sync_devices_user on public.sync_devices (user_id);

-- Revisión por persona: bajar cambios es «todo lo que tenga rev mayor que la última vista».
create sequence public.sync_rev_seq;

-- Elementos cifrados: kind 1 marcadores, 2 ajustes (hasta 16 tipos). item_id es al azar,
-- nunca derivado de la dirección.
create table public.sync_items (
  user_id    uuid not null default auth.uid() references auth.users (id) on delete cascade,
  kind       smallint not null check (kind between 1 and 16),
  item_id    uuid not null,
  rev        bigint not null default nextval('public.sync_rev_seq'),
  device_id  uuid references public.sync_devices (id) on delete set null,
  deleted    boolean not null default false,
  ct         text check (length(ct) <= 16384),
  updated_at timestamptz not null default now(),
  primary key (user_id, kind, item_id),
  check (deleted or ct is not null)
);
create index sync_items_pull on public.sync_items (user_id, rev);
create index sync_items_device on public.sync_items (device_id);

-- Dueño, revisión y fecha los pone el servidor: el cliente no puede escribirlos.
create function public.sync_items_stamp() returns trigger
language plpgsql security invoker set search_path = '' as $$
begin
  new.user_id := auth.uid();
  new.rev := nextval('public.sync_rev_seq');
  new.updated_at := now();
  return new;
end $$;
create trigger sync_items_stamp before insert or update on public.sync_items
  for each row execute function public.sync_items_stamp();

create function public.sync_keyring_stamp() returns trigger
language plpgsql security invoker set search_path = '' as $$
begin
  new.user_id := auth.uid();
  new.updated_at := now();
  return new;
end $$;
create trigger sync_keyring_stamp before insert or update on public.sync_keyring
  for each row execute function public.sync_keyring_stamp();

-- Cupo por persona: 5 000 elementos (unos 80 MB como máximo) y 10 equipos. Cuenta con RLS, así
-- que solo ve las filas de quien escribe.
create function public.sync_quota() returns trigger
language plpgsql security invoker set search_path = '' as $$
begin
  if tg_table_name = 'sync_items' then
    -- Un elemento que ya existe (subida con on_conflict) no cuenta como nuevo.
    if not exists (select 1 from public.sync_items
                   where user_id = auth.uid() and kind = new.kind and item_id = new.item_id)
       and (select count(*) from public.sync_items where user_id = auth.uid()) >= 5000 then
      raise exception 'cupo de sincronización lleno' using errcode = '54000';
    end if;
  elsif tg_table_name = 'sync_devices' then
    new.user_id := auth.uid();
    if (select count(*) from public.sync_devices where user_id = auth.uid()) >= 10 then
      raise exception 'demasiados equipos' using errcode = '54000';
    end if;
  end if;
  return new;
end $$;
create trigger sync_items_quota before insert on public.sync_items
  for each row execute function public.sync_quota();
create trigger sync_devices_quota before insert on public.sync_devices
  for each row execute function public.sync_quota();

alter table public.sync_keyring enable row level security;
alter table public.sync_devices enable row level security;
alter table public.sync_items   enable row level security;

create policy sync_keyring_own on public.sync_keyring for all to authenticated
  using (user_id = (select auth.uid())) with check (user_id = (select auth.uid()));
create policy sync_devices_own on public.sync_devices for all to authenticated
  using (user_id = (select auth.uid())) with check (user_id = (select auth.uid()));
create policy sync_items_own on public.sync_items for all to authenticated
  using (user_id = (select auth.uid()))
  with check (
    user_id = (select auth.uid())
    and (device_id is null or exists (
      select 1 from public.sync_devices d
      where d.id = device_id and d.user_id = (select auth.uid()) and not d.revoked))
  );

-- Permisos: nada para anon ni public; leer, crear y cambiar (sin borrar) para quien inició
-- sesión. Las funciones de los triggers no se pueden llamar desde la API.
revoke all on public.sync_keyring, public.sync_devices, public.sync_items from anon, public;
revoke all on sequence public.sync_rev_seq from anon, public;
grant select, insert, update on public.sync_keyring, public.sync_devices, public.sync_items
  to authenticated;
grant usage on sequence public.sync_rev_seq to authenticated;
revoke execute on function public.sync_items_stamp(), public.sync_keyring_stamp(),
  public.sync_quota() from anon, authenticated, public;
