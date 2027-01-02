import {pushAccount} from '../../../../lib/push-account';
import {parsePushNotificationRequest} from '../../../../lib/push-policy';
import {crossOrigin} from '../../../../lib/same-origin';
import {rememberSchedule,scheduleStored} from '../../../../lib/push-schedule';
export const runtime='nodejs';
export async function POST(request:Request){
 const refused=crossOrigin(request);if(refused)return refused;
 const text=await request.text();if(text.length>24576)return Response.json({error:'Request too large.'},{status:413});
 // The same resets from the same sign-in as a moment ago are already stored (lib/push-schedule.ts).
 const authorization=request.headers.get('authorization')??'';
 if(scheduleStored(authorization,text,Date.now()))return Response.json({ok:true});
 const account=await pushAccount(request);if(!account)return Response.json({error:'Sign in required.'},{status:401});
 let raw;try{raw=JSON.parse(text);}catch{return Response.json({error:'Invalid request.'},{status:400});}
 if(!raw||typeof raw!=='object'||typeof raw.desktop_id!=='string'||!/^[0-9a-f]{32}$/.test(raw.desktop_id)||!Array.isArray(raw.schedules)||raw.schedules.length>32)return Response.json({error:'Invalid schedules.'},{status:400});
 const now=Date.now();
 const rows=[];
 for(const item of raw.schedules){
  if(!item||typeof item!=='object')return Response.json({error:'Invalid reset.'},{status:400});
  const value=parsePushNotificationRequest(item);
  const due=Date.parse(item.due_at);
  if(!value||item.event!=='limit_reset'||!Number.isFinite(due)||due<=now||due>now+32*86400000)return Response.json({error:'Invalid reset.'},{status:400});
  value.body=value.body.replace('’s limit has reset.','’s limit is expected to reset now.');
  value.sealed={};
  rows.push({desktop_id:raw.desktop_id,user_id:account.user.id,event_id:value.event_id,due_at:new Date(due).toISOString(),payload:value});
 }
 const {error}=await account.client.rpc('replace_reset_schedules',{items:rows,desktop:raw.desktop_id});
 if(error)return Response.json({error:'Could not schedule resets.'},{status:503});
 rememberSchedule(authorization,text,Date.now());
 return Response.json({ok:true});
}
