
### Reset notifications while computers are offline

A signed-in desktop with Remote notifications enabled registers upcoming reset
times from fresh provider readings. The account sends “expected to reset”
notifications even if the desktop later sleeps. A confirmed reset uses the same
delivery ID, so it does not send another phone alert for that window.

Apply migration 20261228010000_reset_schedule.sql before deploying the website.
The reset-notifications.yml GitHub Actions schedule calls /api/push/due every
five minutes. Set the same CRON_SECRET in GitHub Actions repository secrets and
the website Production environment. Configure SUPABASE_SERVICE_ROLE_KEY on the
website server alongside the existing push credentials. The service key must
never be exposed to browsers. GitHub scheduling and push delivery can be delayed.
Notices older than one hour are discarded.

The queue contains provider names, reset times and notification links. It contains
no conversation content or provider credentials. Each desktop replaces its own
future schedules. It sends them when they change and again every six hours, at
most once a minute, and waits from a minute up to an hour after a refusal.
Disabling reset alerts clears its schedules at the next online sync. Revoking
push subscriptions prevents delivery.
