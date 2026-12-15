import {handleRefresh} from '../../../../../lib/oauth-broker/broker';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Sign-in service for the Noyce desktop app. See docs/oauth-broker.md.
export async function POST(request:Request,{params}:{params:Promise<{provider:string}>}){
 const {provider}=await params;
 return handleRefresh(request,provider,{env:process.env,fetch});
}
