import { createClient } from "@supabase/supabase-js";

export const supabaseUrl =
  process.env.NEXT_PUBLIC_SUPABASE_URL ||
  "https://jjnuxngvhuvxkxrfmnqx.supabase.co";

export const supabasePublishableKey =
  process.env.NEXT_PUBLIC_SUPABASE_PUBLISHABLE_KEY ||
  "sb_publishable_o2ZiGak7RHq_cmL81BOeZQ_g7JJeyCI";

// The `noyce account login` page shows a code meant for a terminal; never exchange it here.
export const supabase = createClient(supabaseUrl, supabasePublishableKey, {
  auth: { detectSessionInUrl: !globalThis.location?.pathname?.startsWith("/auth/cli") },
});
