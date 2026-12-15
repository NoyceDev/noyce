// Pure helpers for Settings > Discord (unit-tested directly by node --test).

/** The Discord Developer Portal, where people create their bot. */
export const DISCORD_PORTAL = 'https://discord.com/developers/applications';

/** What is wrong with a pasted Application ID and how to fix it, or null when it is fine or empty. */
export function discordAppIdProblem(value: string): string | null {
  const id = value.trim();
  if (!id || /^\d{17,20}$/.test(id)) return null;
  if (id.split('.').length === 3) return 'That looks like the bot token. It goes in step 3. Here, paste the Application ID from General Information: a long number.';
  return 'That is not a Discord Application ID. Open General Information in the Developer Portal and copy Application ID, a number of 17 to 20 digits.';
}
