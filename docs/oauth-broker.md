# Sign-in service (OAuth broker)

The Noyce website hosts a small sign-in service under `/api/oauth/`. It lets the desktop app sign in to GitHub, GitLab, Linear, Jira and Bitbucket without shipping a client secret in the app. It stores nothing: the desktop keeps the PKCE verifier, a signed `state` carries the rest, and the client secrets stay in the server's environment.

The code is in `web/lib/oauth-broker/` (provider table, signed state, handlers) and `web/app/api/oauth/` (route files). Tests are in `web/test/oauth-broker.test.mjs`.

## Flow

1. The desktop makes a random verifier, starts a listener on `127.0.0.1:<port>`, and calls `begin` with the verifier's SHA-256 (base64url) as `challenge`.
2. It opens `authorize_url` in the browser. After consent, the provider sends the browser to `https://noyce.dev/api/oauth/{p}/callback`.
3. The callback checks the signed state and sends the browser to `http://127.0.0.1:{port}/oauth/{p}/finish?code&state`. It only ever redirects to `127.0.0.1` on the port signed into the state. If the state is invalid or expired, it shows a short page and does not redirect.
4. The desktop posts `code`, `state` and its `verifier` to `token`, which checks them and exchanges the code with the client secret.

## Endpoints

Every JSON answer has `v: 1`. Errors are `{v: 1, error, error_description}`. Request bodies must be `application/json` and at most 8 KiB.

| Endpoint | Request | Answer |
| :--- | :--- | :--- |
| `POST /api/oauth/{p}/begin` | `{challenge, port, scopes?}` | `{v, authorize_url, state, expires_at}` (`expires_at` is Unix seconds, 10 minutes ahead) |
| `GET /api/oauth/{p}/callback` | `?code&state` or `?error&error_description&state` from the provider | 302 to `http://127.0.0.1:{port}/oauth/{p}/finish` with `code` (or `error`, `error_description`) and `state`; an HTML page on a bad state |
| `POST /api/oauth/{p}/token` | `{code, state, verifier}` | `{v, access_token, refresh_token?, expires_in?, refresh_expires_in?, scope?, token_type}`; Jira also gets `accessible_resources` |
| `POST /api/oauth/{p}/refresh` | `{refresh_token}` | the same token shape |
| `POST /api/oauth/{p}/revoke` | `{token}` | `{v, revoked: true}`; 501 `revoke_not_supported` for Jira and Bitbucket |
| `GET /api/oauth/config` | none | `{v, providers: {github, gitlab, linear, jira, bitbucket}}`, each true or false |

`{p}` is `github`, `gitlab`, `linear`, `jira` or `bitbucket`. `port` is a whole number from 1024 to 65535. `challenge` is 43 base64url characters. `scopes` replaces the default scopes for providers that take a scope parameter (GitLab, Linear, Jira).

Error codes:

| Status | `error` | Meaning |
| :--- | :--- | :--- |
| 400 | `invalid_request` | A field is missing or not valid, or the body is not JSON. |
| 400 | `invalid_state` / `state_expired` | The state was tampered with, is for another provider, or is older than 10 minutes. |
| 400 | `invalid_verifier` | `sha256(verifier)` does not match the challenge in the state. |
| 400 | `invalid_grant` | The provider rejected the code or refresh token (expired, used or revoked). Sign in again. |
| 400 | `invalid_scope` | The provider refused the scopes. |
| 404 | `unknown_provider` | `{p}` is not one of the five providers. |
| 413 | `body_too_large` | The body is over 8 KiB. |
| 415 | `unsupported_media_type` | The body is not `application/json`. |
| 429 | `rate_limited` | Too many requests from this IP address; see `Retry-After`. |
| 501 | `revoke_not_supported` | The provider has no revoke endpoint. |
| 502 | `invalid_client` | The provider rejected the app credentials. A server setup problem. |
| 502 | `upstream_error` / `upstream_unreachable` | The provider failed or could not be reached. |
| 503 | `not_configured` / `upstream_rate_limited` | This provider is not set up on the server, or the provider is limiting requests. |
| 504 | `upstream_timeout` | The provider did not answer within 10 seconds. |

## Protections

- The state is `base64url(JSON {v, p, challenge, port, nonce, exp})` + `.` + `base64url(HMAC-SHA256)`, checked in constant time, valid for 10 minutes.
- No CORS headers. The callers are the desktop daemon, not browsers.
- Upstream calls time out after 10 seconds.
- Rate limit: 30 requests per IP address per minute, counted in memory. Each serverless instance keeps its own count, so this is best effort, not a hard limit.
- Logs carry only the provider, the operation and the outcome. Codes, tokens, verifiers, state and secrets are never logged or returned.

## Providers

| Provider | PKCE | Secret | Default scopes | Notes |
| :--- | :--- | :--- | :--- | :--- |
| GitHub (GitHub App) | yes | required | none (the app's permissions) | Revoke is `DELETE https://api.github.com/applications/{client_id}/token` with the app credentials. Turn on "Expire user authorization tokens" to get refresh tokens. |
| GitLab (gitlab.com) | yes | optional | `api read_user` | Register a non-confidential app; the secret is sent only if set. |
| Linear | yes | optional | `read,write,issues:create,comments:create` | Uses `actor=user` and `prompt=consent`. |
| Jira (Atlassian 3LO) | no | required | `read:jira-work write:jira-work read:jira-user offline_access` | The token answer adds `accessible_resources`. No revoke endpoint. |
| Bitbucket Cloud | no | required | set on the OAuth consumer | Token calls use basic auth with key and secret. No revoke endpoint. |

## Callback URL to register

Register this callback URL with each provider, with `{p}` replaced:

```
https://noyce.dev/api/oauth/{p}/callback
```

- GitHub App: "Callback URL" is `https://noyce.dev/api/oauth/github/callback`.
- GitLab application: "Redirect URI" is `https://noyce.dev/api/oauth/gitlab/callback`, scopes `api` and `read_user`, "Confidential" off.
- Linear OAuth application: "Callback URLs" is `https://noyce.dev/api/oauth/linear/callback`.
- Atlassian developer console (OAuth 2.0 3LO): "Callback URL" is `https://noyce.dev/api/oauth/jira/callback`, with the Jira API scopes above.
- Bitbucket OAuth consumer: "Callback URL" is `https://noyce.dev/api/oauth/bitbucket/callback`, with the permissions Noyce needs (for example account, repositories, pull requests).

If `NOYCE_OAUTH_PUBLIC_ORIGIN` is set, use that origin in place of `https://noyce.dev`.

## Environment variables

| Name | Required | Value |
| :--- | :--- | :--- |
| `NOYCE_OAUTH_STATE_KEY` | yes | At least 32 random characters, for example `openssl rand -base64 48`. Without it every provider reports false. |
| `NOYCE_OAUTH_GITHUB_CLIENT_ID` / `NOYCE_OAUTH_GITHUB_CLIENT_SECRET` | both | GitHub App client ID and a client secret. |
| `NOYCE_OAUTH_GITLAB_CLIENT_ID` / `NOYCE_OAUTH_GITLAB_CLIENT_SECRET` | ID; secret optional | GitLab application ID and secret. |
| `NOYCE_OAUTH_LINEAR_CLIENT_ID` / `NOYCE_OAUTH_LINEAR_CLIENT_SECRET` | ID; secret optional | Linear client ID and secret. |
| `NOYCE_OAUTH_JIRA_CLIENT_ID` / `NOYCE_OAUTH_JIRA_CLIENT_SECRET` | both | Atlassian app client ID and secret. |
| `NOYCE_OAUTH_BITBUCKET_CLIENT_ID` / `NOYCE_OAUTH_BITBUCKET_CLIENT_SECRET` | both | Bitbucket consumer key and secret. |
| `NOYCE_OAUTH_PUBLIC_ORIGIN` | no | The site origin used in `redirect_uri`. Defaults to `https://noyce.dev`. |

`/api/oauth/config` reports a provider as true when the state key is set, its client ID is set, and its secret is set for the providers that need one (GitHub, Jira, Bitbucket). It never returns the values.

### Setting them in Vercel

1. Open the project in the Vercel dashboard, then Settings, then Environment Variables.
2. Add each name above for the Production environment (and Preview if previews should sign in; previews then need their own `NOYCE_OAUTH_PUBLIC_ORIGIN` and a registered callback for that origin). Mark the secrets and the state key as Sensitive.
3. Redeploy so the functions pick up the new values.
4. Check `https://noyce.dev/api/oauth/config`: every provider you set up should be true.

From the CLI, `vercel env add NOYCE_OAUTH_STATE_KEY production` does the same and prompts for the value.

Changing `NOYCE_OAUTH_STATE_KEY` only cancels sign-ins that are in progress. Rotating a provider secret needs no change on the desktop.
