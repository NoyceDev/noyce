import { forgetRecent } from './recent-chats';
import type { Source } from './source';

export type AccountMode =
  | { mode: 'shared' }
  | { mode: 'isolated' }
  | { mode: 'custom_path'; path: string };

export interface ProfileAgentConfig {
  enabled: boolean;
  account_mode: AccountMode;
  default_model?: string | null;
}

export interface ProfileCopyOptions {
  source_profile_id: string;
  agents: boolean;
  git_forges: boolean;
  issue_trackers: boolean;
  bots_and_chat: boolean;
  mcp_servers: boolean;
}

export interface UnifiedProfile {
  id: string;
  name: string;
  color: string;
  is_default: boolean;
  repo_rules: string[];
  folder_rules: string[];
  agents: Record<string, ProfileAgentConfig>;
  agent_statuses?: Record<string, { sign_in?: string; path?: string }>;
  browser_partition?: string;
  created_at?: string;
  updated_at?: string;
}

export interface SaveUnifiedProfileInput {
  id?: string;
  name: string;
  color?: string;
  repo_rules: string[];
  folder_rules: string[];
  agents?: Record<string, ProfileAgentConfig>;
  copy?: ProfileCopyOptions;
}

export const PROFILE_AGENTS: { id: string; label: string }[] = [
  { id: 'claude-code', label: 'Claude Code' },
  { id: 'codex', label: 'Codex' },
  { id: 'antigravity', label: 'Antigravity' },
  { id: 'opencode', label: 'OpenCode' },
];

export const PROFILE_COLORS = [
  '#3B82F6',
  '#10B981',
  '#8B5CF6',
  '#F59E0B',
  '#EC4899',
  '#06B6D4',
];

export async function listUnifiedProfiles(source: Source): Promise<{
  profiles: UnifiedProfile[];
  activeProfileId: string;
}> {
  const reply = await source.command({ type: 'unified_profiles' }, 'unified_profiles');
  return {
    profiles: Array.isArray(reply.profiles) ? (reply.profiles as UnifiedProfile[]) : [],
    activeProfileId: typeof reply.active_profile_id === 'string' && reply.active_profile_id
      ? reply.active_profile_id
      : 'default',
  };
}

export async function activateUnifiedProfile(source: Source, id: string): Promise<string> {
  const reply = await source.command({ type: 'unified_profile_activate', id }, 'unified_profile_activate_ack');
  forgetRecent(source);
  return typeof reply.active_profile_id === 'string' && reply.active_profile_id ? reply.active_profile_id : id;
}

export async function saveUnifiedProfile(
  source: Source,
  input: SaveUnifiedProfileInput,
): Promise<{ profile: UnifiedProfile; activeProfileId: string }> {
  const reply = await source.command(
    { type: 'unified_profile_save', ...input },
    'unified_profile_save_ack',
  );
  return {
    profile: reply.profile as UnifiedProfile,
    activeProfileId: typeof reply.active_profile_id === 'string' ? reply.active_profile_id : 'default',
  };
}

export async function deleteUnifiedProfile(
  source: Source,
  id: string,
  deleteIsolatedHomes = false,
): Promise<boolean> {
  const reply = await source.command(
    { type: 'unified_profile_delete', id, delete_isolated_homes: deleteIsolatedHomes },
    'unified_profile_delete_ack',
  );
  return Boolean(reply.deleted);
}

export async function setUnifiedProfileAgentEnabled(
  source: Source,
  id: string,
  agent: string,
  enabled: boolean,
): Promise<{ profile: UnifiedProfile; activeProfileId: string }> {
  const reply = await source.command(
    { type: 'unified_profile_agent_enabled', id, agent, enabled },
    'unified_profile_save_ack',
  );
  return {
    profile: reply.profile as UnifiedProfile,
    activeProfileId: typeof reply.active_profile_id === 'string' ? reply.active_profile_id : 'default',
  };
}

export async function unlinkUnifiedProfileAgent(
  source: Source,
  id: string,
  agent: string,
): Promise<{ profile: UnifiedProfile; activeProfileId: string }> {
  const reply = await source.command(
    { type: 'unified_profile_agent_unlink', id, agent },
    'unified_profile_save_ack',
  );
  return {
    profile: reply.profile as UnifiedProfile,
    activeProfileId: typeof reply.active_profile_id === 'string' ? reply.active_profile_id : 'default',
  };
}
