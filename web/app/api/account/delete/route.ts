import {createClient} from '@supabase/supabase-js';
import {pushAccount} from '../../../../lib/push-account';
import {supabaseUrl} from '../../../../lib/supabase';
import {crossOrigin} from '../../../../lib/same-origin';

// Deletes the signed-in account (Settings > Account on the website and phone). The database function
// delete_my_account() does it with the caller's own token. SUPABASE_SERVICE_ROLE_KEY, server-only, is
// a fallback for a project where that migration is not applied; without either, the caller is told to
// email instead. Every step acts only on the user the access token belongs to.

/** Every account table, children first. Deleting the sign-in also cascades to the tables with a foreign key. */
const TABLES=['noyce_lost','noyce_jake_inbox','noyce_jake_items','noyce_jake_keys','noyce_jake_devices','noyce_jake_closed','noyce_jake_holder','noyce_credential_items','noyce_credential_hosts','gnomcode_push_delivery','gnomcode_push_subscription','gnomcode_usage_record','gnomcode_session_meta','spawnt_device_requests','spawnt_desktops'];
/** A table that was never created holds nothing to delete. */
const MISSING=new Set(['42P01','PGRST205']);

export async function POST(request:Request){
  const refused=crossOrigin(request);if(refused)return refused;
  const account=await pushAccount(request);
  if(!account)return Response.json({error:'Your sign-in has ended. Sign in again, then delete your account.'},{status:401});
  let typed:unknown;try{typed=(await request.json())?.email;}catch{typed=undefined;}
  const email=account.user.email?.toLowerCase();
  if(!email || typeof typed!=='string' || typed.trim().toLowerCase()!==email)return Response.json({error:'Type your account email exactly to confirm.'},{status:400});

  const {error}=await account.client.rpc('delete_my_account');
  if(!error)return Response.json({ok:true});

  const key=process.env.SUPABASE_SERVICE_ROLE_KEY;
  if(!key){
    const notSetUp=error.code==='PGRST202' || error.code==='42883';
    return notSetUp
      ? Response.json({error:'Deleting from the app is not set up on this server yet. Nothing was deleted.',fallback:'email'},{status:503})
      : Response.json({error:'The account service did not delete your account. Nothing was deleted; try again in a moment.',fallback:'email'},{status:502});
  }
  const admin=createClient(supabaseUrl,key,{auth:{persistSession:false,autoRefreshToken:false}});
  for(const table of TABLES){
    const {error:failed}=await admin.from(table).delete().eq('user_id',account.user.id);
    if(failed && !MISSING.has(failed.code))return Response.json({error:'The account service refused the deletion. Some data may remain; try again in a moment.'},{status:502});
  }
  const {error:userError}=await admin.auth.admin.deleteUser(account.user.id);
  if(userError)return Response.json({error:'Your data was deleted but the sign-in was not. Try again in a moment.'},{status:502});
  return Response.json({ok:true});
}
