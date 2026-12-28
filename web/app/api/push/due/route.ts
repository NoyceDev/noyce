import {createClient} from '@supabase/supabase-js';
import {supabaseUrl} from '../../../../lib/supabase';
import {deliverPush} from '../../../../lib/deliver-push';
import type {ParsedPushRequest} from '../../../../lib/push-policy';
export const runtime='nodejs';
export async function GET(request:Request){
 const secret=process.env.CRON_SECRET;
 if(!secret||request.headers.get('authorization')!=='Bearer '+secret)return Response.json({error:'Unauthorized'},{status:401});
 const key=process.env.SUPABASE_SERVICE_ROLE_KEY;if(!key)return Response.json({error:'Scheduler unavailable'},{status:503});
 const client=createClient(supabaseUrl,key,{auth:{persistSession:false,autoRefreshToken:false}});
 const {data,error}=await client.from('gnomcode_reset_schedule').select('*').lte('due_at',new Date().toISOString()).limit(100);
 if(error)return Response.json({error:'Queue unavailable'},{status:503});
 for(const row of data??[]){
  if(Date.parse(row.due_at)>Date.now()-3600000){
   const result=await deliverPush({client,user:{id:row.user_id} as never},row.payload as ParsedPushRequest);
   if(!result.ok)continue;
  }
  await client.from('gnomcode_reset_schedule').delete().eq('user_id',row.user_id).eq('event_id',row.event_id).eq('desktop_id',row.desktop_id);
 }
 return Response.json({ok:true});
}
