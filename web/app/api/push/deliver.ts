import webpush from 'web-push';
import {pushAccount} from '../../../lib/push-account';
import {notificationSubscription,parsePushNotificationRequest} from '../../../lib/push-policy';
import {FCM_ENDPOINT_PREFIX,fcmToken,isFcmConfigured,sendFcm} from '../../../lib/fcm';
import {isVapidConfigured,VAPID_PUBLIC_KEY,VAPID_PRIVATE_KEY,VAPID_SUBJECT} from '../../../lib/vapid';
export async function deliverPush(account:NonNullable<Awaited<ReturnType<typeof pushAccount>>>,value:NonNullable<ReturnType<typeof parsePushNotificationRequest>>){
 if(!isVapidConfigured() && !isFcmConfigured())return Response.json({error:'Background notifications are not configured.'},{status:503});
 const {data:subscriptions,error}=await account.client.from('gnomcode_push_subscription').select('endpoint,subscription').eq('user_id',account.user.id).limit(32);
 if(error)return Response.json({error:'Notification storage is unavailable.'},{status:503});
 if(!subscriptions?.length)return Response.json({ok:true,devices:0});
 const {data:claim,error:claimError}=await account.client.from('gnomcode_push_delivery').upsert({user_id:account.user.id,event_id:value.event_id},{onConflict:'user_id,event_id',ignoreDuplicates:true}).select('event_id');
 if(claimError)return Response.json({error:'Could not record notification delivery.'},{status:503});
 if(!claim?.length)return Response.json({ok:true,duplicate:true});
 const message={title:value.title,body:value.body,tag:value.tag,data:value.data};
 let sent=0,failed=false;
 await Promise.all(subscriptions.map(async row=>{
   // Each device gets only what was sealed for it.
   const sealed=value.sealed[(row.subscription as {kid?:string} | null)?.kid ?? ''];
   if(row.endpoint.startsWith(FCM_ENDPOINT_PREFIX)){
     const token=fcmToken(row.subscription);if(!token || !isFcmConfigured())return;
     const result=await sendFcm(token,{title:value.title,body:value.body,tag:value.tag,url:value.data.url,sealed});
     if(result==='sent')sent++;else if(result==='gone')await account.client.from('gnomcode_push_subscription').delete().eq('user_id',account.user.id).eq('endpoint',row.endpoint);else failed=true;
     return;
   }
   const subscription=notificationSubscription(row.subscription);if(!subscription || !isVapidConfigured())return;
   try {await webpush.sendNotification(subscription,JSON.stringify({...message,sealed}),{vapidDetails:{subject:VAPID_SUBJECT,publicKey:VAPID_PUBLIC_KEY,privateKey:VAPID_PRIVATE_KEY},TTL:120,timeout:8000});sent++;}
   catch(error){const status=(error as {statusCode?:number}).statusCode;if(status===404 || status===410)await account.client.from('gnomcode_push_subscription').delete().eq('user_id',account.user.id).eq('endpoint',row.endpoint);else failed=true;}
 }));
 await account.client.from('gnomcode_push_delivery').delete().eq('user_id',account.user.id).lt('created_at',new Date(Date.now()-86400000).toISOString());
 if(failed && !sent){await account.client.from('gnomcode_push_delivery').delete().eq('user_id',account.user.id).eq('event_id',value.event_id);return Response.json({error:'Push service did not accept the notification.'},{status:502});}
 return Response.json({ok:true,devices:sent});
}
