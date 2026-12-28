begin;
create table public.gnomcode_reset_schedule (
 user_id uuid not null references auth.users(id) on delete cascade,
 desktop_id text not null check(desktop_id ~ '^[0-9a-f]{32}$'),
 event_id text not null check(length(event_id) between 1 and 256),
 due_at timestamptz not null,
 payload jsonb not null check(octet_length(payload::text)<8192),
 primary key(user_id,desktop_id,event_id)
);
create index reset_schedule_due on public.gnomcode_reset_schedule(due_at);
alter table public.gnomcode_reset_schedule enable row level security;
grant select,insert,update,delete on public.gnomcode_reset_schedule to authenticated,service_role;
create policy reset_owner on public.gnomcode_reset_schedule for all to authenticated
 using ((select auth.uid())=user_id) with check ((select auth.uid())=user_id);
create function public.replace_reset_schedules(items jsonb, desktop text) returns void
 language plpgsql security invoker set search_path=public as $$
begin
 if jsonb_array_length(items)>32 then raise exception 'Too many resets'; end if;
 delete from public.gnomcode_reset_schedule where user_id=auth.uid()
   and desktop_id=desktop;
 insert into public.gnomcode_reset_schedule
 select auth.uid(), desktop, x.event_id,x.due_at,x.payload
 from jsonb_to_recordset(items) as x(event_id text,due_at timestamptz,payload jsonb)
 on conflict do nothing;
end $$;
revoke all on function public.replace_reset_schedules(jsonb,text) from public,anon;
grant execute on function public.replace_reset_schedules(jsonb,text) to authenticated;
notify pgrst,'reload schema';
commit;
