import {handleCallback} from '../../../../../lib/oauth-broker/broker';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// The provider sends the browser here after consent; this forwards it to the desktop's loopback listener.
export async function GET(request:Request,{params}:{params:Promise<{provider:string}>}){
 const {provider}=await params;
 return handleCallback(request,provider,{env:process.env,fetch});
}
