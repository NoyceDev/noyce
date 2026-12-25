-- Jake in the account, steps 3 and 4: which computer has him, and what is written in one go
-- (crates/core/src/jake/home.rs, crates/daemon/src/jake/house.rs and account.rs).
--
-- WHO HAS HIM is decided here and nowhere else. The computer that has him says so again every 10
-- seconds (`noyce_jake_beat`), and only while the person has more than one computer. 30 seconds
-- after the last word another computer may take him; before that `noyce_jake_take` answers `held`,
-- unless he was given back. All times are this database's own, so a wrong clock on a computer
-- changes nothing, and the answers carry ages and no times.
--
-- The time keeps two computers from both running something. The EPOCH decides what counts: it goes
-- up with every take, every write carries it, and one with an older epoch is refused in the same
-- transaction. A computer that slept through all of this can write nothing.
--
-- A COMPUTER THAT WAITS asks one question every 10 seconds (`noyce_jake_home`), and every 3 while
-- something may change soon. It takes no lock and writes nothing. The answer also says how far the
-- items, the deletions, the keys and the list of devices are and how many messages wait, so it asks
-- for those only when there is something new.
--
-- Errors are one word, as in the migrations before this one.
-- Apply after 20261225210000_jake_devices.sql. Can be run again.
begin;

alter table public.noyce_jake_holder
  -- When the computer that has him, or had him last, was last heard of.
  add column if not exists renewed_at timestamptz,
  -- He was given back by a computer that had stopped before. Nobody has to wait for it.
  add column if not exists released boolean not null default true;

-- What everybody with the current key may know of him, from the row as it is. An age and no time:
-- the clocks of the computers are never compared with this one.
create or replace function public.noyce_jake_told(mine public.noyce_jake_holder)
returns jsonb
language sql
stable
security definer
set search_path = ''
as $$
  select jsonb_build_object(
    'holder', mine.holder,
    'epoch', mine.epoch,
    'age_ms', case when mine.renewed_at is not null
      then greatest(0, (extract(epoch from clock_timestamp() - mine.renewed_at) * 1000)::bigint) end,
    'released', mine.released,
    'position', mine.position,
    'swept', mine.swept,
    'generation', mine.generation,
    'roster_version', mine.roster_version,
    'waiting', (select count(*) from public.noyce_jake_inbox i where i.user_id = mine.user_id and i.taken_at is null)
  );
$$;

-- The one question of a computer that waits. No lock: it must not hold up a write.
create or replace function public.noyce_jake_home(p_proof bytea)
returns jsonb
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder;
begin
  select * into mine from public.noyce_jake_holder where user_id = (select auth.uid());
  if not found then
    raise exception 'not_set_up' using errcode = 'PT404';
  end if;
  if mine.proof is null or p_proof is null or sha256(p_proof) is distinct from mine.proof then
    raise exception 'not_proven' using errcode = 'PT403';
  end if;
  return public.noyce_jake_told(mine);
end;
$$;

-- As before, and refused with `held` while another computer was heard of in the last 30 seconds
-- and has not given him back. A computer takes over from itself at once: after a restart it has
-- no epoch any more. A device that was removed while it had him counts as one that was heard of.
create or replace function public.noyce_jake_take(p_proof bytea, p_device text, p_epoch bigint)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
  taken bigint;
begin
  -- First whether this device may have him at all: `held` means that asking again helps.
  taken := public.noyce_jake_take(p_device, p_epoch);
  if mine.holder is distinct from p_device
    and not mine.released and mine.renewed_at > clock_timestamp() - interval '30 seconds' then
    raise exception 'held' using errcode = 'PT409';
  end if;
  update public.noyce_jake_holder set renewed_at = clock_timestamp(), released = false
    where user_id = mine.user_id;
  return taken;
end;
$$;

-- The computer that has him is still there. `old_epoch` when somebody else took him, or when he
-- was given back. Answers what `noyce_jake_home` does, so it needs no second question.
create or replace function public.noyce_jake_beat(p_proof bytea, p_epoch bigint)
returns jsonb
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
begin
  if mine.holder is null or mine.epoch is distinct from p_epoch then
    raise exception 'old_epoch' using errcode = 'PT409';
  end if;
  update public.noyce_jake_holder set renewed_at = clock_timestamp(), released = false
    where user_id = mine.user_id returning * into mine;
  return public.noyce_jake_told(mine);
end;
$$;

-- Gives Jake back: the next computer needs not wait, and counts from now. Too late, it does nothing.
create or replace function public.noyce_jake_release(p_proof bytea, p_epoch bigint)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
begin
  update public.noyce_jake_holder set holder = null, released = true, renewed_at = clock_timestamp()
    where user_id = mine.user_id and holder is not null and epoch = p_epoch;
end;
$$;

-- Writes several items as one: all of them or none, so what belongs together arrives together.
-- Each is {"name","previous","generation","format","deleted","sealed" (hex),"inbox"} and follows
-- the rules of noyce_jake_put, in this order. Answers the position of the last one.
create or replace function public.noyce_jake_put_all(p_proof bytea, p_epoch bigint, p_items jsonb)
returns bigint
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
  one jsonb;
  last bigint;
begin
  if jsonb_typeof(p_items) is distinct from 'array' or jsonb_array_length(p_items) not between 1 and 200 then
    raise exception 'incomplete' using errcode = 'PT409';
  end if;
  for one in select value from jsonb_array_elements(p_items) loop
    last := public.noyce_jake_put(p_epoch, one->>'name', (one->>'previous')::bigint, (one->>'generation')::bigint,
      (one->>'format')::integer, (one->>'deleted')::boolean, decode(one->>'sealed','hex'), one->>'inbox');
  end loop;
  -- Whoever writes is there.
  update public.noyce_jake_holder set renewed_at = clock_timestamp() where user_id = mine.user_id;
  return last;
end;
$$;

-- Takes a waiting message that becomes no item: a request, or bytes nobody can open. True for the
-- one call that took it, so what it asks for is done once. Only the computer that has him may.
create or replace function public.noyce_jake_taken(p_proof bytea, p_epoch bigint, p_id text)
returns boolean
language plpgsql
security definer
set search_path = ''
as $$
declare
  mine public.noyce_jake_holder := public.noyce_jake_proven(p_proof);
begin
  if mine.holder is null or mine.epoch is distinct from p_epoch then
    raise exception 'old_epoch' using errcode = 'PT409';
  end if;
  update public.noyce_jake_inbox set taken_at = now(), sealed = null
    where user_id = mine.user_id and id = p_id and taken_at is null;
  return found;
end;
$$;

revoke all on function public.noyce_jake_told(public.noyce_jake_holder) from public, anon, authenticated;
revoke all on function public.noyce_jake_home(bytea), public.noyce_jake_take(bytea,text,bigint),
  public.noyce_jake_beat(bytea,bigint), public.noyce_jake_release(bytea,bigint),
  public.noyce_jake_put_all(bytea,bigint,jsonb), public.noyce_jake_taken(bytea,bigint,text) from public, anon;
grant execute on function public.noyce_jake_home(bytea), public.noyce_jake_take(bytea,text,bigint),
  public.noyce_jake_beat(bytea,bigint), public.noyce_jake_release(bytea,bigint),
  public.noyce_jake_put_all(bytea,bigint,jsonb), public.noyce_jake_taken(bytea,bigint,text) to authenticated;

comment on column public.noyce_jake_holder.renewed_at is 'When the computer that has Jake, or had him last, was last heard of.';
comment on column public.noyce_jake_holder.released is 'Jake was given back, so the next computer needs not wait.';

notify pgrst,'reload schema';
commit;
