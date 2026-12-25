// The containers the tests of Jake's account start, each named by its digest, so every run on
// every machine uses the same bytes. Both are the ones a Supabase project runs.
// To move to a newer one: pull it, read its digest (docker images --digests) and change it here.

/** Postgres as Supabase ships it, with its roles and auth schema. About 1.7 GB unpacked. */
export const POSTGRES = 'public.ecr.aws/supabase/postgres:17.6.1.171@sha256:658d1c9b09ae4f61b8e95087b6859181b4b7d6940d769cf7b605609c8aad43e9';
/** The HTTP side of the account's database. About 41 MB unpacked. */
export const POSTGREST = 'public.ecr.aws/supabase/postgrest:v16.6@sha256:5ce030c153500fe90ba157da4da8ba99ab51d3bc7b95e071bd0b544b67a632f7';
