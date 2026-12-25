-- Jake in the account, step 2: a new device gets the keys, a device is removed, and starting over
-- (crates/core/src/jake/join.rs, keyring.rs and roster.rs). Nothing in a released Noyce uses it.
--
-- A new device makes a code that never reaches this database. What is kept here is made with it:
--   - `tag` on the waiting device: which device and key the code belongs to. An approved device
--     finds the waiting one by it after the person typed or scanned the code.
--   - `answer`, `answered_by` and `answered_generation`: which approved device let it in, with
--     which key, and up to which key generation. The new device checks it with its own code
--     before it trusts that key.
-- Both are keyed hashes over a code of 80 random bits that holds for ten minutes on the new
-- device. Somebody who can read them could try codes; that is out of reach in ten minutes, and the
-- new device accepts nothing afterwards.
--
-- The list of approved devices with their keys is sealed with Jake's key and kept on the
-- account's row (`roster`). It is written by any approved device, not only by the computer that
-- runs him, so it has its own function with its own version instead of an item's epoch. The
-- database still cannot tell an approved device from one that is only signed in: such a device
-- can replace the list with bytes nobody can open, as it can everything else (see the header of
-- 20261225180000). Devices keep the last list they could open and say so.
--
-- The list is always sealed with the current key generation. When a device is removed, the next
-- generation and its first list begin in one step, and the last list of the generation before is
-- kept beside it (`farewell`). A device that was off reads that one with the key it still has:
-- it either finds itself removed, or learns which devices the next key may come from.
--
-- Apply after 20261225180000_jake_in_the_account.sql. Can be run again.
begin;

alter table public.noyce_jake_devices
  add column if not exists tag text check (tag ~ '^[a-f0-9]{64}$'),
  add column if not exists answer text check (answer ~ '^[a-f0-9]{64}$'),
  add column if not exists answered_by text check (answered_by ~ '^[a-f0-9]{32}$'),
  add column if not exists answered_generation bigint check (answered_generation >= 1);
-- A tag is set when the device lists itself and never changed: a new code is a new row.
grant insert (tag) on public.noyce_jake_devices to authenticated;
grant update (answer, answered_by, answered_generation) on public.noyce_jake_devices to authenticated;

alter table public.noyce_jake_holder
  add column if not exists roster bytea check (octet_length(roster) between 32 and 32800),
  add column if not exists roster_version bigint not null default 0,
  add column if not exists roster_generation bigint not null default 0,
  add column if not exists roster_format integer not null default 0,
  add column if not exists farewell bytea check (octet_length(farewell) between 32 and 32800),
  add column if not exists farewell_version bigint not null default 0,
  add column if not exists farewell_generation bigint not null default 0,
  add column if not exists farewell_format integer not null default 0;

-- Writes version `p_previous` + 1 of the sealed list of approved devices. Only with the current
-- key generation, and never over what a newer Noyce wrote.
create or replace function public.noyce_jake_put_roster(
  p_previous bigint, p_generation bigint, p_format integer, p_sealed bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if mine.roster_version is distinct from p_previous then
    raise exception 'wrong_version' using errcode = 'PT409';
  end if;
  if mine.generation is distinct from p_generation then
    raise exception 'old_generation' using errcode = 'PT409';
  end if;
  if p_format is null or p_format < 1 or mine.roster_format > p_format then
    raise exception 'newer_format' using errcode = 'PT409';
  end if;
  update public.noyce_jake_holder set roster = p_sealed, roster_version = p_previous + 1,
    roster_generation = p_generation, roster_format = p_format where user_id = mine.user_id;
end;
$$;

-- Removes a device: starts the next key generation with the keys sealed for those who stay,
-- deletes the device with its sealed keys, and replaces the list of devices with version
-- `p_previous` + 1, sealed with the new key, in one step. Nothing in between can be left half
-- done, and nobody else writes a list in between. The list before it is kept as the farewell.
-- `p_recovery` holds the keys of older generations that are still read, sealed for the new
-- recovery code (generation to hex), so the old code stops opening all of them at once.
create or replace function public.noyce_jake_remove(
  p_sender text, p_device text, p_generation bigint, p_sealed jsonb, p_recovery jsonb,
  p_previous bigint, p_format integer, p_roster bytea
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_lock();
begin
  if not exists (select 1 from public.noyce_jake_devices where user_id = mine.user_id and id = p_device) then
    raise exception 'unknown_device' using errcode = 'PT404';
  end if;
  if p_sealed ? p_device then
    raise exception 'sealed_for_removed' using errcode = 'PT409';
  end if;
  if mine.roster_version is distinct from p_previous then
    raise exception 'wrong_version' using errcode = 'PT409';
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
  delete from public.noyce_jake_devices where user_id = mine.user_id and id = p_device;
  update public.noyce_jake_holder set
    farewell = roster, farewell_version = roster_version,
    farewell_generation = roster_generation, farewell_format = roster_format,
    roster = p_roster, roster_version = p_previous + 1,
    roster_generation = p_generation, roster_format = p_format
    where user_id = mine.user_id;
end;
$$;

-- Start over, for when every device and the recovery code are gone: deletes Jake's keys, items,
-- waiting messages and devices of the caller's account. The account, its sign-in and everything
-- else in it stay. Counters only go up, so nothing a device from before still holds can pass for
-- something new: no epoch and no key generation is ever given out twice. The generation that was
-- current is given up as well: a device from before, which may be the stolen one, finds no key for
-- the next one and cannot go on with the old one.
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
  update public.noyce_jake_holder set holder = null, epoch = epoch + 1, generation = generation + 1,
    items = 0, gone = 0, bytes = 0, swept = position,
    roster = null, roster_version = 0, roster_generation = 0, roster_format = 0,
    farewell = null, farewell_version = 0, farewell_generation = 0, farewell_format = 0
    where user_id = mine.user_id;
end;
$$;

revoke all on function public.noyce_jake_put_roster(bigint,bigint,integer,bytea),
  public.noyce_jake_remove(text,text,bigint,jsonb,jsonb,bigint,integer,bytea), public.noyce_jake_start_over() from public, anon;
grant execute on function public.noyce_jake_put_roster(bigint,bigint,integer,bytea),
  public.noyce_jake_remove(text,text,bigint,jsonb,jsonb,bigint,integer,bytea), public.noyce_jake_start_over() to authenticated;

comment on table public.noyce_jake_holder is 'Which computer runs Jake, the epoch, key generation, position and size counters of the account, and the list of approved devices, sealed with Jake''s key: the current one and the last one of the key generation before.';
comment on column public.noyce_jake_devices.tag is 'Keyed hash made with the code a waiting device shows. Not the code.';
comment on column public.noyce_jake_devices.answer is 'Keyed hash made with that code by the device that approved this one. Not the code.';

notify pgrst,'reload schema';
commit;
