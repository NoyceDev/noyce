import type {PushSubscription} from 'web-push';

const EVENT_LABELS:Record<string,string>={
  approval_waiting:'Needs approval',
  turn_finished:'Turn finished',
  background_task_finished:'Background task finished',
  background_task_failed:'Background task failed',
  limit_low:'Limit low',
  limit_running_out:'Runs out soon. Open Noyce to continue in another agent',
  limit_reset:'Limit reset',
  session_stopped:'Agent stopped',
  needs_attention:'Needs attention',
  budget_warning:'Budget warning',
  budget_exceeded:'Budget limit reached'
};

export interface ParsedPushRequest {
  event_id:string;
  title:string;
  body:string;
  tag:string;
  data:{url:string;event?:string};
}

function cleanPushField(value:unknown,maxLength:number):string | null {
  if(value===undefined || value===null)return '';
  if(typeof value!=='string')return null;
  const cleaned=value.replace(/[\x00-\x1f\x7f]/g,' ').replace(/\s+/g,' ').trim();
  if(cleaned.length<=maxLength)return cleaned;
  return `${cleaned.slice(0,Math.max(0,maxLength-3)).trimEnd()}...`;
}

export function parsePushNotificationRequest(value:unknown):ParsedPushRequest | null {
  if(!value || typeof value!=='object')return null;
  const raw=value as Record<string,unknown>;
  if(typeof raw.event_id!=='string' || !/^[A-Za-z0-9:._-]{1,256}$/.test(raw.event_id) || raw.kind!=='agent_event')return null;
  let targetUrl='/console';
  if(raw.conversation_id!==undefined && raw.conversation_id!==null && raw.conversation_id!==''){
    if(typeof raw.conversation_id!=='string' || !/^[A-Za-z0-9:._-]{1,128}$/.test(raw.conversation_id))return null;
    targetUrl=`/console#/chat/${encodeURIComponent(raw.conversation_id)}`;
  }
  if(raw.event===undefined){
    return {
      event_id:raw.event_id,
      title:'Noyce',
      body:'An agent needs your attention or finished its turn. Open Noyce for details.',
      tag:raw.event_id,
      data:{url:targetUrl}
    };
  }
  if(typeof raw.event!=='string' || !Object.prototype.hasOwnProperty.call(EVENT_LABELS,raw.event))return null;
  const eventLabel=EVENT_LABELS[raw.event];
  const agent=cleanPushField(raw.agent,32);
  const hostName=cleanPushField(raw.host_name,32);
  const profileName=cleanPushField(raw.profile_name,24);
  if(agent===null || hostName===null || profileName===null)return null;
  let body='';
  if(hostName){
    const scope=profileName?`[${hostName} · ${profileName}] `:`[${hostName}] `;
    const actor=agent?`${agent}: `:'';
    body=`${scope}${actor}${eventLabel}`;
  }else{
    const prefix=agent?`[${agent}] `:'';
    body=`${prefix}${eventLabel}`;
  }
  return {
    event_id:raw.event_id,
    title:'Noyce',
    body:body.slice(0,240),
    tag:raw.event_id,
    data:{url:targetUrl,event:raw.event}
  };
}

export function notificationSubscription(value:unknown):PushSubscription | null {
  if(!value || typeof value !== 'object')return null;
  const sub=value as Partial<PushSubscription>;
  if(typeof sub.endpoint !== 'string' || sub.endpoint.length>2048 || !sub.keys)return null;
  try {
    const url=new URL(sub.endpoint);
    const allowed=['fcm.googleapis.com','web.push.apple.com','updates.push.services.mozilla.com'].includes(url.hostname)
      || url.hostname.endsWith('.push.services.mozilla.com') || url.hostname.endsWith('.notify.windows.com');
    if(!allowed || url.protocol!=='https:' || url.username || url.password || url.port || url.hash)return null;
  }catch{return null;}
  if(!/^[A-Za-z0-9_-]{86,88}$/.test(sub.keys.p256dh) || !/^[A-Za-z0-9_-]{22,24}$/.test(sub.keys.auth))return null;
  return {endpoint:sub.endpoint,keys:{p256dh:sub.keys.p256dh,auth:sub.keys.auth}};
}
