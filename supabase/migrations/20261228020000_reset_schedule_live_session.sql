-- Follow-up for installations that already applied the reset queue migration.
begin;
alter policy reset_owner on public.gnomcode_reset_schedule
 using (((select auth.uid())=user_id) and (select public.noyce_session_live()))
 with check (((select auth.uid())=user_id) and (select public.noyce_session_live()));
notify pgrst,'reload schema';
commit;
