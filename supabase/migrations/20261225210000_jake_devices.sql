-- Jake in the account, step 2: a new device gets the keys, a device is removed, and starting over
-- (crates/core/src/jake/join.rs, keyring.rs and roster.rs). Nothing in a released Noyce uses it.
--
-- WHO MAY WRITE. Being signed in is not enough any more. A device that has Jake's key of the
-- current generation makes a proof from it (an HMAC over a fixed label, the account and the
-- generation). The account keeps the SHA-256 of that proof, set by whoever started the
-- generation, and every function that changes something of Jake's asks for the proof: starting a
-- generation, writing the list of devices, writing keys, removing a device, taking Jake, writing
-- an item and leaving a message. No table of his can be written directly. A device that was
-- removed has the key of the generation before and so an old proof: it is refused, as is anybody
-- who is only signed in. Open without a proof are three things, because nobody has a key then:
-- listing a new device that waits, the first key of an account that has none, and start over.
--
-- A NEW DEVICE makes a code that never reaches this database. What is kept here is made with it:
--   - `tag` on the waiting device: which device and key the code belongs to. An approved device
--     finds the waiting one by it after the person typed or scanned the code.
--   - `answer`, `answered_by` and `answered_generation`: which approved device let it in, with
--     which key, and up to which key generation. The new device checks it with its own code
--     before it trusts that key.
-- Both are keyed hashes over a code of 80 random bits that holds for ten minutes on the new
-- device. Somebody who can read them could try codes; that is out of reach in ten minutes, and the
-- new device accepts nothing afterwards. A device's id is made from its key, so no other key can
-- stand under an id. A waiting row that never got a key goes after a quarter of an hour.
--
-- THE LIST of approved devices with their keys is sealed with Jake's key and kept on the
-- account's row (`roster`), one version after the other within a key generation.
--
-- THE CHAIN. A removal starts the next key generation. The same call writes the closing list of
-- the generation that ends (`noyce_jake_closed`): who stays, sealed with the key that ends. It is
-- written once, kept for every generation, and nothing replaces or deletes it but start over. A
-- device goes from one key to the next only through it: it opens the closing list with the key it
-- has, finds itself on it, and takes the next key only from a device that list names.
--
-- Apply after 20261225180000_jake_in_the_account.sql. Can be run again.
begin;

alter table public.noyce_jake_devices
  add column if not exists tag text check (tag ~ '^[a-f0-9]{64}$'),
  add column if not exists answer text check (answer ~ '^[a-f0-9]{64}$'),
  add column if not exists answered_by text check (answered_by ~ '^[a-f0-9]{32}$'),
  add column if not exists answered_generation bigint check (answered_generation >= 1),
  -- What the device that let this one in knows of the others, sealed from device to device.
  add column if not exists memory bytea check (octet_length(memory) between 32 and 32800);
-- Rows are written by the functions below only.
revoke insert, update, delete on public.noyce_jake_devices from authenticated;

alter table public.noyce_jake_holder
  add column if not exists roster bytea check (octet_length(roster) between 32 and 32800),
  add column if not exists roster_version bigint not null default 0,
  add column if not exists roster_generation bigint not null default 0,
  add column if not exists roster_format integer not null default 0,
  -- SHA-256 of the proof that a device with the current key makes. Null while there is no key.
  add column if not exists proof bytea check (octet_length(proof) = 32);
-- From an earlier draft of this step: one list from before the last removal.
alter table public.noyce_jake_holder
  drop column if exists farewell, drop column if exists farewell_version,
  drop column if exists farewell_generation, drop column if exists farewell_format;

-- The closing list of each key generation that ended: who stayed, sealed with the key that ended.
create table if not exists public.noyce_jake_closed (
  user_id uuid not null references auth.users(id) on delete cascade,
  generation bigint not null check (generation >= 1),
  format integer not null check (format >= 1),
  sealed bytea not null check (octet_length(sealed) between 32 and 32800),
  created_at timestamptz not null default now(),
  primary key (user_id,generation)
);
alter table public.noyce_jake_closed enable row level security;
revoke all on public.noyce_jake_closed from anon, authenticated;
grant select on public.noyce_jake_closed to authenticated;
drop policy if exists jake_closed_owner on public.noyce_jake_closed;
create policy jake_closed_owner on public.noyce_jake_closed for select to authenticated using ((select auth.uid()) = user_id);

-- The one check of who may write: the caller's row, locked until the transaction ends, when the
-- caller has Jake's key of the current generation. The proof never goes into a message.
create or replace function public.noyce_jake_proven(p_proof bytea)
returns public.noyce_jake_holder
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if mine.proof is null or p_proof is null or sha256(p_proof) is distinct from mine.proof then
    raise exception 'not_proven' using errcode = 'PT403';
  end if;
  return mine;
end;
$$;

-- Lists a device that waits: for its code to be typed, for the first key, or with the recovery
-- code. Anybody signed in may, because a new device has no key yet. It only adds: a row that is
-- there stays as it is. Waiting rows that never got a key are cleared away here.
create or replace function public.noyce_jake_list(
  p_id text, p_kind text, p_name text, p_public_key text, p_tag text default null
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := (select auth.uid());
begin
  if me is null then
    raise exception 'Sign in to list a device.' using errcode = '42501';
  end if;
  if p_public_key is null
    or p_id is distinct from left(encode(sha256(convert_to('noyce-jake-device-v1|' || p_public_key, 'UTF8')), 'hex'), 32) then
    raise exception 'not_its_key' using errcode = 'PT409';
  end if;
  delete from public.noyce_jake_devices d
    where d.user_id = me and d.created_at < now() - interval '15 minutes'
      and not exists (select 1 from public.noyce_jake_keys k where k.user_id = d.user_id and k.recipient = d.id);
  insert into public.noyce_jake_devices(user_id,id,kind,name,public_key,tag)
    values (me,p_id,p_kind,p_name,p_public_key,p_tag);
end;
$$;

-- The first key of an account that has none: a new account, or one that was started over. `p_next`
-- is the SHA-256 of the proof of that key. The first list of devices is written with it.
create or replace function public.noyce_jake_first(
  p_sender text, p_generation bigint, p_sealed jsonb, p_next bytea, p_format integer, p_roster bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if mine.proof is not null or exists (select 1 from public.noyce_jake_keys where user_id = mine.user_id) then
    raise exception 'already_set_up' using errcode = 'PT409';
  end if;
  if p_next is null or octet_length(p_next) <> 32 or p_format is null or p_format < 1 or p_roster is null then
    raise exception 'incomplete' using errcode = 'PT409';
  end if;
  perform public.noyce_jake_put_keys(p_sender, p_generation, true, p_sealed);
  update public.noyce_jake_holder set proof = p_next, roster = p_roster, roster_version = 1,
    roster_generation = p_generation, roster_format = p_format where user_id = mine.user_id;
end;
$$;

-- Writes version `p_previous` + 1 of the sealed list of approved devices, with the current key
-- generation, and never over what a newer Noyce wrote. With `p_leave` that device's row goes in
-- the same step: the last device leaves, and no new key is started for nobody.
drop function if exists public.noyce_jake_put_roster(bigint,bigint,integer,bytea);
create or replace function public.noyce_jake_put_roster(
  p_proof bytea, p_previous bigint, p_format integer, p_sealed bytea, p_leave text default null
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
begin
  if mine.roster_version is distinct from p_previous then
    raise exception 'wrong_version' using errcode = 'PT409';
  end if;
  if p_format is null or p_format < 1 or mine.roster_format > p_format or p_sealed is null then
    raise exception 'newer_format' using errcode = 'PT409';
  end if;
  update public.noyce_jake_holder set roster = p_sealed, roster_version = p_previous + 1,
    roster_generation = mine.generation, roster_format = p_format where user_id = mine.user_id;
  if p_leave is not null then
    delete from public.noyce_jake_devices where user_id = mine.user_id and id = p_leave;
  end if;
end;
$$;

-- One step of an approved device that changes who has a key: keys of generations that are in use
-- (`p_sealed`: generation, then who it is for, then hex), and the list that names them. For a new
-- device also what it checks with its code (`p_answer`) and what the device that lets it in
-- knows of the others (`p_memory`). All of it or nothing.
create or replace function public.noyce_jake_seal(
  p_proof bytea, p_sender text, p_sealed jsonb, p_previous bigint, p_format integer, p_roster bytea,
  p_device text default null, p_answer text default null, p_memory bytea default null
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
  one record;
begin
  for one in select e.key, e.value from jsonb_each(coalesce(p_sealed, '{}'::jsonb)) as e(key,value) loop
    if one.key !~ '^[0-9]{1,15}$' then
      raise exception 'old_generation' using errcode = 'PT409';
    end if;
    perform public.noyce_jake_put_keys(p_sender, one.key::bigint, false, one.value);
  end loop;
  perform public.noyce_jake_put_roster(p_proof, p_previous, p_format, p_roster);
  if p_device is not null then
    update public.noyce_jake_devices set state = 'approved', memory = p_memory, answer = p_answer,
      answered_by = case when p_answer is not null then p_sender end,
      answered_generation = case when p_answer is not null then mine.generation end
      where user_id = mine.user_id and id = p_device;
    if not found then
      raise exception 'unknown_device' using errcode = 'PT404';
    end if;
  end if;
end;
$$;

-- Removes devices: starts the next key generation with the keys sealed for those who stay
-- (`p_sealed`), deletes every other device of the account with its sealed keys, a waiting one
-- included, writes the closing list of the generation that ends (`p_closed`) and the first list of
-- the new one (`p_roster`), and takes the proof of the new key (`p_next`, its SHA-256). One step:
-- nothing of it can be left half done. It asks for no version of the list: what the person
-- confirmed replaces it. It is refused when somebody started the next generation meanwhile,
-- because the proof is that of the generation before then.
-- `p_recovery` holds the keys of older generations that are still read, sealed for the new
-- recovery code (generation to hex), so the old code stops opening all of them at once.
drop function if exists public.noyce_jake_remove(text,text,bigint,jsonb,jsonb,bigint,integer,bytea);
create or replace function public.noyce_jake_remove(
  p_proof bytea, p_sender text, p_generation bigint, p_sealed jsonb, p_recovery jsonb,
  p_next bytea, p_format integer, p_closed bytea, p_roster bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
begin
  if p_next is null or octet_length(p_next) <> 32 or p_closed is null or p_roster is null or p_sealed is null then
    raise exception 'incomplete' using errcode = 'PT409';
  end if;
  if p_format is null or p_format < 1 or mine.roster_format > p_format then
    raise exception 'newer_format' using errcode = 'PT409';
  end if;
  if exists (select 1 from jsonb_object_keys(coalesce(p_recovery, '{}'::jsonb)) as e(key)
      where e.key !~ '^[0-9]{1,15}$' or e.key::bigint not between 1 and mine.generation) then
    raise exception 'old_generation' using errcode = 'PT409';
  end if;
  insert into public.noyce_jake_keys (user_id,generation,recipient,sealed)
    select mine.user_id, e.key::bigint, 'recovery', decode(e.value,'hex')
    from jsonb_each_text(coalesce(p_recovery, '{}'::jsonb)) as e(key,value)
    on conflict (user_id,generation,recipient) do update set sealed = excluded.sealed, created_at = now();
  perform public.noyce_jake_put_keys(p_sender, p_generation, true, p_sealed);
  delete from public.noyce_jake_devices d where d.user_id = mine.user_id and not (p_sealed ? d.id);
  insert into public.noyce_jake_closed(user_id,generation,format,sealed)
    values (mine.user_id, mine.generation, p_format, p_closed);
  update public.noyce_jake_holder set proof = p_next, roster = p_roster, roster_version = 1,
    roster_generation = p_generation, roster_format = p_format where user_id = mine.user_id;
end;
$$;

-- Start over, for when every device and the recovery code are gone: deletes Jake's keys, lists,
-- closing lists, items, waiting messages and devices of the caller's account. Anybody signed in
-- may, because nobody has a key then. The account, its sign-in and everything else in it stay, and
-- so does what a computer keeps of Jake on its own disk. Counters only go up, so nothing a device
-- from before still holds can pass for something new: no epoch and no key generation is ever
-- given out twice. The generation that was current is given up as well, and no closing list leads
-- on from it: a device from before, which may be the stolen one, stops there.
create or replace function public.noyce_jake_start_over()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  delete from public.noyce_jake_inbox where user_id = mine.user_id;
  delete from public.noyce_jake_items where user_id = mine.user_id;
  delete from public.noyce_jake_keys where user_id = mine.user_id;
  delete from public.noyce_jake_devices where user_id = mine.user_id;
  delete from public.noyce_jake_closed where user_id = mine.user_id;
  update public.noyce_jake_holder set holder = null, epoch = epoch + 1, generation = generation + 1,
    items = 0, gone = 0, bytes = 0, swept = position, proof = null,
    roster = null, roster_version = 0, roster_generation = 0, roster_format = 0
    where user_id = mine.user_id;
end;
$$;

-- Step 1's functions, now for devices with the current key only. Each checks the proof and then
-- does what it did (20261225180000). The forms without a proof are closed below.
create or replace function public.noyce_jake_take(p_proof bytea, p_device text, p_epoch bigint)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform public.noyce_jake_proven(p_proof);
  return public.noyce_jake_take(p_device, p_epoch);
end;
$$;

create or replace function public.noyce_jake_release(p_proof bytea, p_epoch bigint)
returns void
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform public.noyce_jake_proven(p_proof);
  perform public.noyce_jake_release(p_epoch);
end;
$$;

create or replace function public.noyce_jake_put(
  p_proof bytea, p_epoch bigint, p_name text, p_previous bigint, p_generation bigint, p_format integer,
  p_deleted boolean, p_sealed bytea, p_inbox text default null
)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform public.noyce_jake_proven(p_proof);
  return public.noyce_jake_put(p_epoch, p_name, p_previous, p_generation, p_format, p_deleted, p_sealed, p_inbox);
end;
$$;

create or replace function public.noyce_jake_send(
  p_proof bytea, p_device text, p_id text, p_generation bigint, p_format integer, p_sealed bytea
)
returns boolean
language plpgsql
security definer
set search_path = ''
as $$
begin
  perform public.noyce_jake_proven(p_proof);
  return public.noyce_jake_send(p_device, p_id, p_generation, p_format, p_sealed);
end;
$$;

-- Only the forms that check the proof can be called. The ones before it, and the function that
-- only adds keys, are used from inside those.
revoke all on function public.noyce_jake_take(text,bigint), public.noyce_jake_release(bigint),
  public.noyce_jake_put(bigint,text,bigint,bigint,integer,boolean,bytea,text),
  public.noyce_jake_send(text,text,bigint,integer,bytea), public.noyce_jake_put_keys(text,bigint,boolean,jsonb),
  public.noyce_jake_proven(bytea) from public, anon, authenticated;
revoke all on function public.noyce_jake_list(text,text,text,text,text),
  public.noyce_jake_first(text,bigint,jsonb,bytea,integer,bytea),
  public.noyce_jake_put_roster(bytea,bigint,integer,bytea,text),
  public.noyce_jake_seal(bytea,text,jsonb,bigint,integer,bytea,text,text,bytea),
  public.noyce_jake_remove(bytea,text,bigint,jsonb,jsonb,bytea,integer,bytea,bytea),
  public.noyce_jake_start_over(), public.noyce_jake_take(bytea,text,bigint),
  public.noyce_jake_release(bytea,bigint),
  public.noyce_jake_put(bytea,bigint,text,bigint,bigint,integer,boolean,bytea,text),
  public.noyce_jake_send(bytea,text,text,bigint,integer,bytea) from public, anon;
grant execute on function public.noyce_jake_list(text,text,text,text,text),
  public.noyce_jake_first(text,bigint,jsonb,bytea,integer,bytea),
  public.noyce_jake_put_roster(bytea,bigint,integer,bytea,text),
  public.noyce_jake_seal(bytea,text,jsonb,bigint,integer,bytea,text,text,bytea),
  public.noyce_jake_remove(bytea,text,bigint,jsonb,jsonb,bytea,integer,bytea,bytea),
  public.noyce_jake_start_over(), public.noyce_jake_take(bytea,text,bigint),
  public.noyce_jake_release(bytea,bigint),
  public.noyce_jake_put(bytea,bigint,text,bigint,bigint,integer,boolean,bytea,text),
  public.noyce_jake_send(bytea,text,text,bigint,integer,bytea) to authenticated;

comment on table public.noyce_jake_holder is 'Which computer runs Jake, the epoch, key generation, position and size counters of the account, the list of approved devices, sealed with Jake''s key, and the hash of the proof a device with the current key makes.';
comment on table public.noyce_jake_closed is 'The closing list of each key generation that ended: who stayed, sealed with the key that ended. Written once by the removal that started the next generation.';
comment on column public.noyce_jake_devices.tag is 'Keyed hash made with the code a waiting device shows. Not the code.';
comment on column public.noyce_jake_devices.answer is 'Keyed hash made with that code by the device that approved this one. Not the code.';
comment on column public.noyce_jake_devices.memory is 'What the device that let this one in knows of the others. Sealed for this device with that device''s key.';

-- Delete my account also clears the closing lists (same function as 20261225180000, plus one table).
create or replace function public.delete_my_account()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := (select auth.uid());
begin
  if me is null then
    raise exception 'Sign in to delete your account.' using errcode = '42501';
  end if;
  delete from public.noyce_jake_inbox where user_id = me;
  delete from public.noyce_jake_items where user_id = me;
  delete from public.noyce_jake_keys where user_id = me;
  delete from public.noyce_jake_devices where user_id = me;
  delete from public.noyce_jake_closed where user_id = me;
  delete from public.noyce_jake_holder where user_id = me;
  delete from public.noyce_credential_items where user_id = me;
  delete from public.noyce_credential_hosts where user_id = me;
  delete from public.gnomcode_push_delivery where user_id = me;
  delete from public.gnomcode_push_subscription where user_id = me;
  delete from public.gnomcode_usage_record where user_id = me;
  delete from public.gnomcode_session_meta where user_id = me;
  delete from public.spawnt_device_requests where user_id = me;
  delete from public.spawnt_desktops where user_id = me;
  -- Also removes the sign-in's identities, sessions and refresh tokens (they cascade).
  delete from auth.users where id = me;
end;
$$;
revoke all on function public.delete_my_account() from public, anon;
grant execute on function public.delete_my_account() to authenticated;

notify pgrst,'reload schema';
commit;
