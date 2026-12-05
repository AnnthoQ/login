-- ΔTH // ACCESS — esquema de Supabase (Postgres) para el login con Google Authenticator.
--
-- Crea la tabla de usuarios y las funciones que llama la app:
--   ath_register(usuario)          -> secreto TOTP + URI otpauth:// para el QR
--   ath_confirm(usuario, codigo)   -> activa la cuenta con el primer código
--   ath_login(usuario, codigo)     -> acceso con usuario + código de 6 dígitos
--
-- La tabla no se puede leer desde la API (RLS sin políticas y sin permisos para
-- anon/authenticated): el secreto solo sale una vez, al registrarse. Las funciones
-- públicas son SECURITY DEFINER y son lo único que la clave publicable puede usar.
--
-- Requiere la extensión pgcrypto (en Supabase vive en el esquema "extensions").

create extension if not exists pgcrypto with schema extensions;

-- ------------------------------------------------------------------ tabla
create table if not exists public.ath_users (
  id              uuid primary key default gen_random_uuid(),
  username        text not null unique check (username ~ '^[a-z0-9_.-]{3,32}$'),
  totp_secret     bytea not null,
  confirmed       boolean not null default false,
  failed_attempts int not null default 0,   -- fallos seguidos desde el último acceso correcto
  lock_level      int not null default 0,   -- cuántos bloqueos lleva (5 min, 15 min, 1 h, 24 h)
  locked_until    timestamptz,
  last_step       bigint,                   -- último intervalo de 30 s usado (evita reusar un código)
  created_at      timestamptz not null default now(),
  last_login      timestamptz
);

alter table public.ath_users enable row level security;
revoke all on public.ath_users from anon, authenticated;

-- ------------------------------------------------------------------ internas
-- Base32 (RFC 4648, sin relleno): formato del secreto que entiende Google Authenticator.
create or replace function public.ath_base32(p bytea)
returns text language plpgsql immutable set search_path = '' as $$
declare
  alphabet text := 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';
  bits int := 0; val int := 0; res text := ''; i int;
begin
  for i in 0 .. length(p) - 1 loop
    val := (val << 8) | get_byte(p, i);
    bits := bits + 8;
    while bits >= 5 loop
      res := res || substr(alphabet, ((val >> (bits - 5)) & 31) + 1, 1);
      bits := bits - 5;
    end loop;
    val := val & ((1 << bits) - 1);
  end loop;
  if bits > 0 then
    res := res || substr(alphabet, ((val << (5 - bits)) & 31) + 1, 1);
  end if;
  return res;
end $$;

-- Código TOTP de 6 dígitos para un intervalo de 30 s (RFC 6238, HMAC-SHA1).
create or replace function public.ath_totp(p_secret bytea, p_step bigint)
returns text language plpgsql immutable set search_path = '' as $$
declare h bytea; off int; bin bigint;
begin
  h := extensions.hmac(int8send(p_step), p_secret, 'sha1');
  off := get_byte(h, 19) & 15;
  bin := ((get_byte(h, off) & 127)::bigint << 24)
       | (get_byte(h, off + 1)::bigint << 16)
       | (get_byte(h, off + 2)::bigint << 8)
       |  get_byte(h, off + 3)::bigint;
  return lpad((bin % 1000000)::text, 6, '0');
end $$;

-- Acepta el código del intervalo actual, el anterior o el siguiente (reloj del
-- teléfono desfasado) y nunca uno ya usado. Devuelve el intervalo o null.
create or replace function public.ath_match(p_secret bytea, p_code text, p_last bigint)
returns bigint language plpgsql stable set search_path = '' as $$
declare now_step bigint := floor(extract(epoch from now()) / 30); d int; s bigint;
begin
  if p_code is null or p_code !~ '^[0-9]{6}$' then return null; end if;
  for d in -1 .. 1 loop
    s := now_step + d;
    if (p_last is null or s > p_last) and public.ath_totp(p_secret, s) = p_code then
      return s;
    end if;
  end loop;
  return null;
end $$;

-- ------------------------------------------------------------------ públicas
-- Registro: los no confirmados caducan a los 10 minutos y no se pueden pisar mientras tanto.
create or replace function public.ath_register(p_username text)
returns json language plpgsql security definer set search_path = '' as $$
declare u text := lower(trim(p_username)); sec bytea; b32 text; existing public.ath_users;
begin
  if u is null or u !~ '^[a-z0-9_.-]{3,32}$' then
    return json_build_object('ok', false, 'error', 'bad_username');
  end if;
  delete from public.ath_users where not confirmed and created_at < now() - interval '10 minutes';
  select * into existing from public.ath_users where username = u;
  if found and existing.confirmed then
    return json_build_object('ok', false, 'error', 'exists');
  end if;
  if found then
    return json_build_object('ok', false, 'error', 'pending');
  end if;
  sec := extensions.gen_random_bytes(20);
  b32 := public.ath_base32(sec);
  insert into public.ath_users (username, totp_secret) values (u, sec);
  return json_build_object(
    'ok', true, 'username', u, 'secret', b32,
    'uri', 'otpauth://totp/ATH:' || u || '?secret=' || b32 || '&issuer=ATH&digits=6&period=30');
exception when unique_violation then
  return json_build_object('ok', false, 'error', 'pending');
end $$;

-- Confirmación: solo dentro de los 10 minutos del registro.
create or replace function public.ath_confirm(p_username text, p_code text)
returns json language plpgsql security definer set search_path = '' as $$
declare u text := lower(trim(p_username)); r public.ath_users; s bigint;
begin
  select * into r from public.ath_users where username = u for update;
  if not found or r.confirmed then
    return json_build_object('ok', false, 'error', 'invalid');
  end if;
  if r.created_at < now() - interval '10 minutes' then
    delete from public.ath_users where id = r.id;
    return json_build_object('ok', false, 'error', 'expired');
  end if;
  s := public.ath_match(r.totp_secret, p_code, r.last_step);
  if s is null then
    return json_build_object('ok', false, 'error', 'bad_code');
  end if;
  update public.ath_users set confirmed = true, last_step = s where id = r.id;
  return json_build_object('ok', true, 'username', u);
end $$;

-- Login: cada 5 fallos seguidos el bloqueo crece (5 min, 15 min, 1 h, 24 h).
-- El contador solo vuelve a 0 con un acceso correcto. Respuesta de error única,
-- exista o no el usuario.
create or replace function public.ath_login(p_username text, p_code text)
returns json language plpgsql security definer set search_path = '' as $$
declare u text := lower(trim(p_username)); r public.ath_users; s bigint; fails int; lvl int;
begin
  select * into r from public.ath_users where username = u for update;
  if not found or not r.confirmed then
    -- mismo trabajo que con un usuario real, para no delatarlo por el tiempo
    perform public.ath_totp(extensions.gen_random_bytes(20), 0);
    return json_build_object('ok', false, 'error', 'invalid');
  end if;
  if r.locked_until is not null and r.locked_until > now() then
    return json_build_object('ok', false, 'error', 'locked',
      'seconds', ceil(extract(epoch from r.locked_until - now()))::int);
  end if;
  s := public.ath_match(r.totp_secret, p_code, r.last_step);
  if s is null then
    fails := r.failed_attempts + 1;
    if fails % 5 = 0 then
      lvl := r.lock_level + 1;
      update public.ath_users
         set failed_attempts = fails, lock_level = lvl,
             locked_until = now() + case lvl when 1 then interval '5 minutes'
                                             when 2 then interval '15 minutes'
                                             when 3 then interval '1 hour'
                                             else interval '24 hours' end
       where id = r.id;
      return json_build_object('ok', false, 'error', 'locked',
        'seconds', case lvl when 1 then 300 when 2 then 900 when 3 then 3600 else 86400 end);
    end if;
    update public.ath_users set failed_attempts = fails where id = r.id;
    return json_build_object('ok', false, 'error', 'invalid');
  end if;
  update public.ath_users
     set failed_attempts = 0, lock_level = 0, locked_until = null, last_step = s, last_login = now()
   where id = r.id;
  return json_build_object('ok', true, 'username', u);
end $$;

-- ------------------------------------------------------------------ permisos
revoke all on function public.ath_base32(bytea), public.ath_totp(bytea, bigint),
  public.ath_match(bytea, text, bigint) from public, anon, authenticated;
revoke all on function public.ath_register(text), public.ath_confirm(text, text),
  public.ath_login(text, text) from public;
grant execute on function public.ath_register(text), public.ath_confirm(text, text),
  public.ath_login(text, text) to anon, authenticated;
