
### Reset notifications while computers are offline

A signed-in desktop with Remote notifications enabled registers upcoming reset
times from fresh provider readings. The account sends “expected to reset”
notifications even if the desktop later sleeps. A confirmed reset uses the same
delivery ID, so it does not send another phone alert for that window.

Apply migration 20261228010000_reset_schedule.sql before deploying the website.
The minute schedule in web/vercel.json calls /api/push/due. Configure CRON_SECRET
and SUPABASE_SERVICE_ROLE_KEY on the website server, alongside the existing push
credentials. The service key must never be exposed to browsers. Hosting must
support cron jobs every minute. Delivery can be delayed by the scheduler or push
service. Notices older than one hour are discarded.

The queue contains provider names, reset times and notification links. It contains
no conversation content or provider credentials. Each desktop replaces its own
future schedules. Disabling reset alerts clears its schedules at the next online
sync. Revoking push subscriptions prevents delivery.
