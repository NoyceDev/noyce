-- Settings > Account > Delete my account, on the website and phone (POST /api/account/delete).
-- Deletes only the caller's own rows and sign-in. Needs no service key: it runs as the function owner,
-- which may delete from auth.users, and takes the user from the caller's token, never from an argument.
-- Apply after 20261204120000_usage_history_backup.sql, which creates the usage tables it clears.
begin;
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
comment on function public.delete_my_account() is 'Deletes the signed-in user''s account data and sign-in. Only ever acts on auth.uid().';
notify pgrst,'reload schema';
commit;
