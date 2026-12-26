-- I lost a device: one step ends every sign-in of the account but the one that asks, and takes
-- every device off Remote. Ending a sign-in here means that its token is worth nothing any more,
-- not only that it is not renewed: a token holds for an hour, and that is an hour too long.
--
-- 1. noyce_session_live() says whether the sign-in a token belongs to still exists. A token
--    without a session id counts as gone. Every rule of every Noyce table asks it, and so does
--    every function that passes by those rules. supabase/tests/lost_device.test.mjs walks all of
--    them and fails for one that does not.
-- 2. noyce_lost_device() is the step. Any device that is signed in may call it, on purpose
--    without a proof of Jake's key: the lost device may be the only one that had it. Whoever holds
--    the lost device and signs in again could call it too. That signs the person out, and lets
--    nobody in.
-- 3. noyce_lost remembers that it happened. Computers read it: from then on they let a device in
--    over Remote only after a yes at that computer, or from a device that has Jake's key
--    (spawnt_device_requests.vouch). What is written here can only make a computer ask, never
--    make it let somebody in.
--
-- Apply after 20261226010000 (Jake's home), in the project's SQL Editor. Repeat-safe. A Noyce that
-- does not know of this keeps working, and one that does keeps working before it is applied.
begin;

create or replace function public.noyce_session_live()
returns boolean
language sql
stable
security definer
set search_path = ''
as $$
  select exists (
    select 1 from auth.sessions s
    where s.user_id = (select auth.uid())
      and s.id::text = nullif(current_setting('request.jwt.claims', true), '')::jsonb ->> 'session_id'
  );
$$;

-- The first line of every function that passes by the rules: who asks, or `signed_out`.
create or replace function public.noyce_signed_in()
returns uuid
language plpgsql
stable
security definer
set search_path = ''
as $$
begin
  if not public.noyce_session_live() then
    raise exception 'signed_out' using errcode = 'PT401';
  end if;
  return (select auth.uid());
end;
$$;

create table if not exists public.noyce_lost (
  user_id uuid primary key references auth.users(id) on delete cascade,
  -- Counts up by one with each lost device.
  step bigint not null check (step >= 1),
  at timestamptz not null default now(),
  -- Made by the device that asked, so the same press sent twice counts once.
  press text not null check (press ~ '^[0-9a-f]{32}$'),
  -- What the person calls the device, to say on the others which one it was.
  name text not null check (char_length(name) between 1 and 80),
  -- Computers that were lost, the last one first. A phone does not connect to one by itself.
  desktops text[] not null default '{}'
    check (cardinality(desktops) <= 32 and array_to_string(desktops, ',') ~ '^([0-9a-f]{32}(,|$))*$'),
  -- Lost devices among Jake's, the last one first: a bag holds a laptop and a phone. One is still to
  -- be taken off while his list names it.
  jake_devices text[] not null default '{}'
    check (cardinality(jake_devices) <= 32 and array_to_string(jake_devices, ',') ~ '^([0-9a-f]{32}(,|$))*$')
);
alter table public.noyce_lost enable row level security;
drop policy if exists lost_owner on public.noyce_lost;
create policy lost_owner on public.noyce_lost for select to authenticated
  using ((select auth.uid()) = user_id);
revoke all on public.noyce_lost from anon, authenticated;
grant select on public.noyce_lost to authenticated;
comment on table public.noyce_lost is 'That the person removed a lost device, when, and what they called it. Read only; written by noyce_lost_device.';

-- The yes of one of Jake's devices, made for this one request, with a mark for each of his
-- computers (31 at most). A computer checks with its own key which device made it, so anybody may
-- write here.
alter table public.spawnt_device_requests add column if not exists vouch jsonb
  check (vouch is null or pg_column_size(vouch) <= 4000);

-- Every rule of every Noyce table also asks whether the sign-in still exists. It walks what is
-- there, so rules from earlier files are not repeated here and one of them cannot be forgotten.
do $$
declare
  rule record;
  live constant text := '(select public.noyce_session_live())';
begin
  -- Names in the rules are written out in full only when nothing is on the path.
  perform set_config('search_path', '', true);
  for rule in
    select p.polname, c.relname,
      pg_catalog.pg_get_expr(p.polqual, p.polrelid) as reads,
      pg_catalog.pg_get_expr(p.polwithcheck, p.polrelid) as writes
    from pg_catalog.pg_policy p
    join pg_catalog.pg_class c on c.oid = p.polrelid
    where c.relnamespace = 'public'::regnamespace and c.relname ~ '^(noyce|spawnt|gnomcode)_'
  loop
    if rule.reads is not null and position('noyce_session_live' in rule.reads) = 0 then
      execute format('alter policy %I on public.%I using ((%s) and %s)', rule.polname, rule.relname, rule.reads, live);
    end if;
    if rule.writes is not null and position('noyce_session_live' in rule.writes) = 0 then
      execute format('alter policy %I on public.%I with check ((%s) and %s)', rule.polname, rule.relname, rule.writes, live);
    end if;
  end loop;
end;
$$;

-- Jake's functions take his lock first, so the question is asked there for all of them.
create or replace function public.noyce_jake_lock()
returns public.noyce_jake_holder
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := public.noyce_signed_in();
  mine public.noyce_jake_holder;
begin
  select * into mine from public.noyce_jake_holder where user_id = me for update;
  if not found then
    raise exception 'not_set_up' using errcode = 'PT404';
  end if;
  return mine;
end;
$$;

-- The one of Jake's functions that takes no lock (same as in 20261225210000, plus the question).
create or replace function public.noyce_jake_list(
  p_id text, p_kind text, p_name text, p_public_key text, p_tag text default null
)
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := public.noyce_signed_in();
begin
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

-- The question of a computer that waits (20261226010000_jake_home.sql) takes no lock either: a lost
-- computer has the key it asks for. The question becomes its first line, and what the function does
-- is not repeated here, so a later version of it is not undone.
do $$
declare
  was text;
begin
  -- Pasted on Windows, the function is stored with CRLF line ends.
  select replace(pg_catalog.pg_get_functiondef(p.oid), E'\r', '') into was from pg_catalog.pg_proc p
    where p.oid = to_regprocedure('public.noyce_jake_home(bytea)') and position('noyce_signed_in' in p.prosrc) = 0;
  if was is null then
    return;
  end if;
  if was !~ E'\nbegin\n' then
    raise exception 'noyce_jake_home is not written as expected';
  end if;
  execute regexp_replace(was, E'\nbegin\n', E'\nbegin\n  perform public.noyce_signed_in();\n');
end;
$$;

-- One more lost device next to the ones that were named before. None of them is ever dropped: any
-- device that is signed in takes the step, so the lost one could push its own name out. The last of
-- the 32 places is for all zeros, which says that nobody knows which one it was: every device is in
-- doubt then.
create or replace function public.noyce_lost_names(p_names text[], p_name text)
returns text[]
language sql
immutable
set search_path = ''
as $$
  select case
    when p_name is null or p_name = any(p_names) then p_names
    when p_name = repeat('0', 32) or cardinality(p_names) < 31 then (p_name || p_names)[1:32]
    when repeat('0', 32) = any(p_names) then p_names
    else (repeat('0', 32) || p_names)[1:32]
  end;
$$;
revoke all on function public.noyce_lost_names(text[],text) from public, anon, authenticated;

-- What a computer or phone asks at every contact: whether a device was lost, and which sign-ins
-- the account has now, so the others can tell the person about a new one. `signed_out` (401) says
-- that the sign-in of the one that asks was ended.
create or replace function public.noyce_lost_state()
returns jsonb
language plpgsql
stable
security definer
set search_path = ''
as $$
declare
  me uuid := public.noyce_signed_in();
  mine text := current_setting('request.jwt.claims', true)::jsonb ->> 'session_id';
  was public.noyce_lost;
begin
  select * into was from public.noyce_lost where user_id = me;
  return jsonb_build_object(
    'step', coalesce(was.step, 0), 'at', was.at, 'press', was.press, 'name', was.name,
    'desktops', to_jsonb(coalesce(was.desktops, '{}'::text[])),
    'jake_devices', to_jsonb(coalesce(was.jake_devices, '{}'::text[])),
    'sessions', (
      select coalesce(jsonb_agg(jsonb_build_object(
        'since', floor(extract(epoch from s.created_at))::bigint,
        -- Not every version of the sign-in service keeps it.
        'agent', left(to_jsonb(s) ->> 'user_agent', 200),
        'mine', s.id::text = mine) order by s.created_at desc), '[]'::jsonb)
      from (select * from auth.sessions where user_id = me order by created_at desc limit 32) s
    )
  );
end;
$$;

-- The step. `p_desktop` is the lost computer in the list of computers and `p_jake` the lost device
-- among Jake's, each null when it is not there.
create or replace function public.noyce_lost_device(
  p_press text, p_name text, p_desktop text default null, p_jake text default null
)
returns jsonb
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := public.noyce_signed_in();
  mine text := current_setting('request.jwt.claims', true)::jsonb ->> 'session_id';
begin
  -- One at a time for an account. Who waited here may have been signed out by the one before.
  perform pg_advisory_xact_lock(hashtextextended('noyce_lost|' || me::text, 0));
  perform public.noyce_signed_in();
  if exists (select 1 from public.noyce_lost where user_id = me and press = p_press) then
    return public.noyce_lost_state();
  end if;

  delete from auth.sessions where user_id = me and id::text <> mine;
  -- Normally gone with their sessions. One from before sessions had ids would still be renewed.
  delete from auth.refresh_tokens where user_id = me::text and session_id::text is distinct from mine;

  delete from public.spawnt_device_requests where user_id = me;
  -- Also ends what other computers seal for its sign-in sync.
  delete from public.spawnt_desktops where user_id = me and id = p_desktop;
  -- A phone that is still the person's saves its address again when it connects.
  delete from public.gnomcode_push_subscription where user_id = me;

  insert into public.noyce_lost as l (user_id,step,press,name,desktops,jake_devices)
    values (me, 1, p_press, p_name, array_remove(array[p_desktop], null), array_remove(array[p_jake], null))
  on conflict (user_id) do update set
    step = l.step + 1, at = now(), press = excluded.press, name = excluded.name,
    desktops = public.noyce_lost_names(l.desktops, p_desktop),
    jake_devices = public.noyce_lost_names(l.jake_devices, p_jake);
  return public.noyce_lost_state();
end;
$$;

-- Delete my account: only for a sign-in that still exists, and also clears noyce_lost (otherwise
-- the same function as 20261225210000).
create or replace function public.delete_my_account()
returns void
language plpgsql
security definer
set search_path = ''
as $$
declare
  me uuid := public.noyce_signed_in();
begin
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
  delete from public.noyce_lost where user_id = me;
  -- Also removes the sign-in's identities, sessions and refresh tokens (they cascade).
  delete from auth.users where id = me;
end;
$$;

revoke all on function public.noyce_session_live(), public.noyce_signed_in(), public.noyce_lost_state(),
  public.noyce_lost_device(text,text,text,text) from public, anon;
-- The rules call the first one as the person who asks.
grant execute on function public.noyce_session_live(), public.noyce_signed_in(), public.noyce_lost_state(),
  public.noyce_lost_device(text,text,text,text) to authenticated;
comment on function public.noyce_session_live() is 'Whether the sign-in this token belongs to still exists. Every rule and every security definer function asks it.';
comment on function public.noyce_lost_device(text,text,text,text) is 'Ends every sign-in of the account but the one that asks and takes every device off Remote. Any signed-in device may call it.';

notify pgrst,'reload schema';
commit;
