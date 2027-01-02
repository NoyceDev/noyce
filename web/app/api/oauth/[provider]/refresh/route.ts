import {handleRefresh} from '../../../../../lib/oauth-broker/broker';
import {crossOrigin} from '../../../../../lib/same-origin';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Sign-in service for the Noyce desktop app. See docs/oauth-broker.md.
export async function POST(request:Request,{params}:{params:Promise<{provider:string}>}){
 const refused=crossOrigin(request);if(refused)return refused;
 const {provider}=await params;
 return handleRefresh(request,provider,{env:process.env,fetch});
}
