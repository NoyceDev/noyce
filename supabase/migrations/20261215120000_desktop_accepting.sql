-- Whether a desktop's own Remote switch currently lets paired phones in. The desktop writes it with
-- each heartbeat; null means a desktop that does not report it yet. Phones read it to show that
-- Remote is paused on that computer instead of retrying a pairing that cannot finish.
alter table public.spawnt_desktops add column if not exists accepting boolean;
