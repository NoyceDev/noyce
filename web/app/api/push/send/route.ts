import {pushAccount} from '../../../../lib/push-account';
import {parsePushNotificationRequest} from '../../../../lib/push-policy';
import {deliverPush} from '../deliver';
import {isVapidConfigured} from '../../../../lib/vapid';
import {isFcmConfigured} from '../../../../lib/fcm';
import {crossOrigin} from '../../../../lib/same-origin';
export const runtime='nodejs';
export async function POST(request:Request){
 const refused=crossOrigin(request);if(refused)return refused;
 const account=await pushAccount(request);if(!account)return Response.json({error:'Sign in required.'},{status:401});
 if(!isVapidConfigured() && !isFcmConfigured())return Response.json({error:'Background notifications are not configured.'},{status:503});
 const text=await request.text();if(text.length>24576)return Response.json({error:'Invalid notification request.'},{status:413});
 let raw:unknown;try{raw=JSON.parse(text);}catch{return Response.json({error:'Invalid request.'},{status:400});}
 const value=parsePushNotificationRequest(raw);if(!value)return Response.json({error:'Invalid event.'},{status:400});
 return deliverPush(account,value);
}
