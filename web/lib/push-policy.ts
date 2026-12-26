import type {PushSubscription} from 'web-push';

// What a device shows that cannot open the sealed words.
const EVENTS:Record<string,(agent:string)=>string>={
  approval_waiting:agent=>`${agent} needs your approval.`,
  turn_finished:agent=>`${agent} is done.`,
  background_task_finished:()=>'A background job is done.',
  background_task_failed:()=>'A background job failed.',
  limit_low:agent=>`${agent}\u2019s limit is running low.`,
  limit_running_out:agent=>`${agent}\u2019s limit runs out soon. You can go on with another agent in Noyce.`,
  limit_reset:agent=>`${agent}\u2019s limit has reset.`,
  session_stopped:agent=>`${agent} stopped before it was done.`,
  needs_attention:agent=>`${agent} ran into a problem.`,
  budget_warning:()=>'A budget is nearly used up.',
  budget_exceeded:()=>'A budget is used up.',
  jake:()=>'New message'
};

/** What the paired computer sealed for each device, by the id of the device's key. */
export type Sealed=Record<string,string>;

export interface ParsedPushRequest {
  event_id:string;
  title:string;
  body:string;
  tag:string;
  data:{url:string;event?:string};
  sealed:Sealed;
}

function cleanPushField(value:unknown,maxLength:number):string | null {
  if(value===undefined || value===null)return '';
  if(typeof value!=='string')return null;
  const cleaned=value.replace(/[\x00-\x1f\x7f]/g,' ').replace(/\s+/g,' ').trim();
  if(cleaned.length<=maxLength)return cleaned;
  return `${cleaned.slice(0,Math.max(0,maxLength-3)).trimEnd()}...`;
}

export const PUSH_KEY_ID=/^[0-9a-f]{32}$/;

/** A device shows one notification per tag: a chat's newest takes the place of its last one. What the person asked for
 * at a time (a reminder, the morning note) keeps its own, so nothing newer hides it unseen. */
function pushTag(eventId:string,conversation:unknown):string {
  return conversation && !/^(reminder|morning)-/.test(eventId)?`chat:${conversation}`:eventId;
}

function sealedWords(value:unknown):Sealed | null {
  if(value===undefined)return {};
  if(!value || typeof value!=='object')return null;
  const entries=Object.entries(value);
  // One box has to fit into the 4 KB a push service takes.
  const fits=entries.length<=8 && entries.every(([kid,box])=>PUSH_KEY_ID.test(kid) && typeof box==='string' && /^[A-Za-z0-9+/]{40,2600}={0,2}$/.test(box));
  return fits?Object.fromEntries(entries):null;
}

export function parsePushNotificationRequest(value:unknown):ParsedPushRequest | null {
  if(!value || typeof value!=='object')return null;
  const raw=value as Record<string,unknown>;
  if(typeof raw.event_id!=='string' || !/^[A-Za-z0-9:._-]{1,256}$/.test(raw.event_id) || raw.kind!=='agent_event')return null;
  const sealed=sealedWords(raw.sealed);
  if(!sealed)return null;
  // The computer that sent it, last in the link: a console from before it was there leaves it out.
  const desktop=typeof raw.desktop_id==='string' && /^[0-9a-f]{32}$/.test(raw.desktop_id)?raw.desktop_id:'';
  let targetUrl=desktop?`/console#/home//${desktop}`:'/console';
  if(raw.conversation_id!==undefined && raw.conversation_id!==null && raw.conversation_id!==''){
    if(typeof raw.conversation_id!=='string' || !/^[A-Za-z0-9:._-]{1,128}$/.test(raw.conversation_id))return null;
    targetUrl=raw.conversation_id==='jake'?'/console#/jake':`/console#/chat/${encodeURIComponent(raw.conversation_id)}${desktop && `/${desktop}`}`;
  }
  if(raw.event===undefined){
    return {
      event_id:raw.event_id,
      title:'Noyce',
      body:'An agent needs your attention or finished its turn. Open Noyce for details.',
      tag:pushTag(raw.event_id,raw.conversation_id),
      data:{url:targetUrl},
      sealed
    };
  }
  if(typeof raw.event!=='string' || !Object.prototype.hasOwnProperty.call(EVENTS,raw.event))return null;
  const agent=cleanPushField(raw.agent,32);
  if(agent===null)return null;
  return {
    event_id:raw.event_id,
    title:raw.event==='jake'?'Jake':'Noyce',
    body:EVENTS[raw.event](agent || 'An agent'),
    tag:pushTag(raw.event_id,raw.conversation_id),
    data:{url:targetUrl,event:raw.event},
    sealed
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
