import {handleConfig} from '../../../../lib/oauth-broker/broker';
export const runtime='nodejs';
export const dynamic='force-dynamic';

// Which providers the sign-in service can serve, so the desktop knows when to use a fallback.
export async function GET(){
 return handleConfig({env:process.env,fetch});
}
