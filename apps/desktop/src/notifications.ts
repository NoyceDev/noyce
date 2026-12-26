import type { BrowserWindow, Notification, ShortcutDetails } from 'electron';

/** The notification each chat shows now. */
const latest=new Map<string,Notification>();

export function retainNotification(notification:Notification,retained:Set<Notification>,onClick:()=>void,platform:NodeJS.Platform,chat=''):void {
  // A chat has one notification: its newest takes the place of the last one. Jake's stay, as one may be a reminder.
  if(chat && chat!=='jake'){const last=latest.get(chat);latest.set(chat,notification);if(last && retained.delete(last))last.close();}
  // A collected toast is removed from Action Center, even after its banner times out.
  if(retained.size>=128){const oldest=retained.values().next().value;if(oldest)retained.delete(oldest);}
  retained.add(notification);
  const release=()=>{retained.delete(notification);if(latest.get(chat)===notification)latest.delete(chat);};
  notification.once('click',()=>{onClick();release();});
  notification.once('failed',release);
  notification.on('close',event=>{
    if(platform!=='win32' || event?.reason==='userCanceled' || event?.reason==='applicationHidden')release();
  });
}

/** Whether the person looks at that chat, or at Jake, right now: then a notification says nothing new. */
export async function lookingAt(window:Pick<BrowserWindow,'isFocused'|'webContents'>|null,to:string|undefined,wait=1000):Promise<boolean> {
  if(!to || !window?.isFocused())return false;
  const url=to==='jake'?'#/jake':`#/chat/${encodeURIComponent(to)}`;
  let timer:NodeJS.Timeout|undefined;
  // A page that hangs does not answer, and does not keep the notification.
  const late=new Promise<boolean>(answer=>{timer=setTimeout(()=>answer(false),wait);});
  try{return await Promise.race([late,window.webContents.executeJavaScript(`window.noyceShows?.(${JSON.stringify(url)}) === true`) as Promise<boolean>]);}
  catch{return false;}
  finally{clearTimeout(timer);}
}

export function repairNotificationShortcut(
  shortcut: string,
  executable: string,
  links: Pick<typeof import('electron').shell, 'readShortcutLink' | 'writeShortcutLink'>,
  icon?: string,
): boolean {
  try {
    const details = links.readShortcutLink(shortcut);
    if (details.target.toLowerCase() !== executable.toLowerCase()) return false;
    const resolvedIcon = icon || details.icon;
    if (details.appUserModelId === 'app.gnomcode.desktop' && (!resolvedIcon || details.icon === resolvedIcon)) return true;
    const options: ShortcutDetails = {
      target: details.target,
      appUserModelId: 'app.gnomcode.desktop',
    };
    if (resolvedIcon) options.icon = resolvedIcon;
    if (typeof details.iconIndex === 'number') options.iconIndex = details.iconIndex;
    if (details.args) options.args = details.args;
    if (details.cwd) options.cwd = details.cwd;
    if (details.description) options.description = details.description;
    return links.writeShortcutLink(shortcut, 'update', options);
  } catch {
    return false;
  }
}
