import {handleWaitlist} from '../../../lib/waitlist';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Jake waitlist sign-up from noyce.dev: adds the address to the Resend contact list.
export async function POST(request:Request){
 return handleWaitlist(request,{env:process.env,fetch});
}
