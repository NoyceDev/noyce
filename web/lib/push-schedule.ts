import {createHash} from 'node:crypto';

// A desktop (2.6.1 to 2.7.1) sends its expected limit resets again every five seconds, nearly always
// the same ones. Storing them replaces the desktop's rows, so storing the same request twice changes
// nothing: for five minutes this server instance answers a repeat without asking the account
// service. Only digests are kept, never the sign-in or the request.

/** How long an unchanged request is taken as stored. */
export const SAME_SCHEDULE_MS=5*60*1000;
const MOST=2000;
const stored=new Map<string,{body:string;at:number}>();
const digest=(text:string)=>createHash('sha256').update(text).digest('base64');

/** Whether the last request stored for this sign-in, less than five minutes ago, was exactly this one. */
export function scheduleStored(authorization:string,body:string,now:number):boolean{
  const last=stored.get(digest(authorization));
  return Boolean(last && now-last.at<SAME_SCHEDULE_MS && last.body===digest(body));
}

/** Call once the account service has stored the request. */
export function rememberSchedule(authorization:string,body:string,now:number):void{
  if(stored.size>=MOST)stored.clear();
  stored.set(digest(authorization),{body:digest(body),at:now});
}

/** For tests. */
export function forgetSchedules():void{stored.clear();}
