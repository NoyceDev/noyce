import {handleReport} from '../../../lib/report';
import {crossOrigin} from '../../../lib/same-origin';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Receives "Report a problem" from the Noyce app (through its local daemon) and emails it with Resend.
export async function POST(request:Request){
 const refused=crossOrigin(request);if(refused)return refused;
 return handleReport(request,{env:process.env,fetch});
}
