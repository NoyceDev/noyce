import {handleReport} from '../../../lib/report';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Receives "Report a problem" from the Noyce app (through its local daemon) and emails it with Resend.
export async function POST(request:Request){
 return handleReport(request,{env:process.env,fetch});
}
