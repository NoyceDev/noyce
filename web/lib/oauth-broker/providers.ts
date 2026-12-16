// Provider definitions for the noyce.dev sign-in service (POST /api/oauth/{p}/...).
// Endpoints and parameters follow each provider's own OAuth documentation.

export type ProviderId = 'github' | 'gitlab' | 'linear' | 'jira' | 'bitbucket';

/** How the client credentials and grant go to the token endpoint. */
export type TokenAuth =
  | 'form' // application/x-www-form-urlencoded, client_id and client_secret in the body
  | 'json' // application/json body, client_id and client_secret in the body
  | 'basic-form'; // HTTP basic auth (client_id:secret) plus a form body

/** How a token is revoked, or null when the provider has no revoke endpoint. */
export type RevokeStyle =
  | 'github' // DELETE /applications/{client_id}/token, basic auth, JSON {access_token}
  | 'form' // POST form {token, client_id, client_secret?}
  | null;

export interface Provider {
  id: ProviderId;
  /** Display name for messages. */
  name: string;
  /** Upper-case part of the env names, NOYCE_OAUTH_<ENV>_CLIENT_ID. */
  env: string;
  authorizeUrl: string;
  tokenUrl: string;
  revokeUrl: string | null;
  revoke: RevokeStyle;
  pkce: boolean;
  /** False when the app works without a secret (PKCE public client); the secret is sent only when set. */
  secretRequired: boolean;
  /** Empty when the provider takes permissions from the app registration, not a scope parameter. */
  defaultScopes: string[];
  /** False when the authorize URL must not carry a scope parameter. */
  scopeParam: boolean;
  scopeSeparator: ' ' | ',';
  tokenAuth: TokenAuth;
  /** Extra fixed parameters on the authorize URL. */
  authorizeExtra: Record<string, string>;
  /** Extra headers on token requests. */
  tokenHeaders: Record<string, string>;
}

export const PROVIDERS: Record<ProviderId, Provider> = {
  github: {
    id: 'github',
    name: 'GitHub',
    env: 'GITHUB',
    authorizeUrl: 'https://github.com/login/oauth/authorize',
    tokenUrl: 'https://github.com/login/oauth/access_token',
    revokeUrl: 'https://api.github.com/applications/{client_id}/token',
    revoke: 'github',
    pkce: true,
    secretRequired: true,
    // A GitHub App's permissions come from its registration; scope is ignored.
    defaultScopes: [],
    scopeParam: false,
    scopeSeparator: ' ',
    tokenAuth: 'form',
    authorizeExtra: {},
    tokenHeaders: { Accept: 'application/json' },
  },
  gitlab: {
    id: 'gitlab',
    name: 'GitLab',
    env: 'GITLAB',
    authorizeUrl: 'https://gitlab.com/oauth/authorize',
    tokenUrl: 'https://gitlab.com/oauth/token',
    revokeUrl: 'https://gitlab.com/oauth/revoke',
    revoke: 'form',
    pkce: true,
    secretRequired: false,
    defaultScopes: ['api', 'read_user'],
    scopeParam: true,
    scopeSeparator: ' ',
    tokenAuth: 'form',
    authorizeExtra: {},
    tokenHeaders: { Accept: 'application/json' },
  },
  linear: {
    id: 'linear',
    name: 'Linear',
    env: 'LINEAR',
    authorizeUrl: 'https://linear.app/oauth/authorize',
    tokenUrl: 'https://api.linear.app/oauth/token',
    revokeUrl: 'https://api.linear.app/oauth/revoke',
    revoke: 'form',
    pkce: true,
    secretRequired: false,
    defaultScopes: ['read', 'write', 'issues:create', 'comments:create'],
    scopeParam: true,
    scopeSeparator: ',',
    tokenAuth: 'form',
    authorizeExtra: { actor: 'user', prompt: 'consent' },
    tokenHeaders: { Accept: 'application/json' },
  },
  jira: {
    id: 'jira',
    name: 'Jira',
    env: 'JIRA',
    authorizeUrl: 'https://auth.atlassian.com/authorize',
    tokenUrl: 'https://auth.atlassian.com/oauth/token',
    revokeUrl: null,
    revoke: null,
    pkce: false,
    secretRequired: true,
    defaultScopes: ['read:jira-work', 'write:jira-work', 'read:jira-user', 'offline_access'],
    scopeParam: true,
    scopeSeparator: ' ',
    tokenAuth: 'json',
    authorizeExtra: { audience: 'api.atlassian.com', prompt: 'consent' },
    tokenHeaders: { Accept: 'application/json' },
  },
  bitbucket: {
    id: 'bitbucket',
    name: 'Bitbucket',
    env: 'BITBUCKET',
    authorizeUrl: 'https://bitbucket.org/site/oauth2/authorize',
    tokenUrl: 'https://bitbucket.org/site/oauth2/access_token',
    revokeUrl: null,
    revoke: null,
    pkce: false,
    secretRequired: true,
    // Bitbucket takes scopes from the OAuth consumer's settings.
    defaultScopes: [],
    scopeParam: false,
    scopeSeparator: ' ',
    tokenAuth: 'basic-form',
    authorizeExtra: {},
    tokenHeaders: { Accept: 'application/json' },
  },
};

export const PROVIDER_IDS = Object.keys(PROVIDERS) as ProviderId[];

export const JIRA_RESOURCES_URL = 'https://api.atlassian.com/oauth/token/accessible-resources';

export function providerFor(id: string): Provider | null {
  return Object.prototype.hasOwnProperty.call(PROVIDERS, id) ? PROVIDERS[id as ProviderId] : null;
}

export interface Credentials {
  clientId: string;
  clientSecret: string | null;
}

/** The app credentials from env, or null when this provider is not set up. Never returned to callers. */
export function credentialsFor(provider: Provider, env: Record<string, string | undefined>): Credentials | null {
  const clientId = env[`NOYCE_OAUTH_${provider.env}_CLIENT_ID`]?.trim() || '';
  const clientSecret = env[`NOYCE_OAUTH_${provider.env}_CLIENT_SECRET`]?.trim() || null;
  if (!clientId) return null;
  if (provider.secretRequired && !clientSecret) return null;
  return { clientId, clientSecret };
}
