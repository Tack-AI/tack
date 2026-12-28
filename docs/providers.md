# Provider Deep Dive

**English | [简体中文](providers.zh-CN.md)**

Provider details for users and contributors: the auth chain, custom provider
schema, and per-provider adapter characteristics. For the registry overview
and model catalog see the root [README.md](../README.md); for per-provider
env vars and settings keys see [configuration.md](configuration.md).

## Auth resolution order

Every LLM call resolves credentials through `AuthResolver`:

1. `--api-key` CLI flag
2. the provider's `apiKey` in `~/.tack/agent/models.json`
3. the provider's environment variable (same variable names as TS pi, e.g.
   `ZAI_API_KEY`, `MOONSHOT_API_KEY`, `KIMI_API_KEY`)
4. credentials stored in `auth.json` (written by `tack login`)

## OAuth login flows

`tack login --provider <id>` runs the provider's OAuth flow when no
`--api-key` is given (ported from TS pi's `auth/oauth/*`):

| Provider | Flow | Notes |
|---|---|---|
| **anthropic** | Browser PKCE | Claude Pro/Max; loopback port 53692 |
| **openai-codex** | Browser (port 1455) or `--device-code` | ChatGPT Plus/Pro |
| **github-copilot** | device code | Enterprise accounts are asked for their domain |
| **openrouter** | PKCE | Exchanges for a permanent key |
| **kimi-coding** | device flow | |
| **xai** | device flow | |
| **radius** | device flow | |

Browser flows race the loopback callback against manual paste; headless
machines can always paste the redirect URL/code, or use `--device-code`.

Credentials are stored in `auth.json` as
`{ "type": "oauth", access, refresh, expires, ... }` (compatible with TS
pi). Expired tokens are proactively refreshed under a per-provider
**cross-process** lock covering the reload → refresh → persist cycle; a
separate store-wide lock prevents unrelated credential writes from being lost.
Once started, the 15-second-bounded refresh is detached from the caller, so a
cancelled request cannot lose a rotated refresh token. Graceful exits wait for
started refreshes, and the commit check never overwrites a newer login or
resurrects a logout. `tack auth-status` shows each provider's credential type
and expiry. Radius credentials additionally record their issuing gateway:
changing `RADIUS_GATEWAY_URL` requires signing in again instead of forwarding
the old gateway's access or refresh token to the new one.

## Active model in the system prompt

Every provider request carries a late `<model>` section with the active model's
name, id, and provider. Model switches and fallback replace only that section,
leaving the stable prompt prefix intact; extensions observe the same current
identity as the provider.

## Custom providers (models.json)

`~/.tack/agent/models.json`, same schema as TS pi:

```jsonc
{
  "providers": {
    "my-provider": {
      "baseUrl": "https://api.example.com/v1",
      "api": "openai-completions",          // adapter type
      "apiKey": "$MY_API_KEY",              // supports $VAR / ${VAR} interpolation
      "headers": { "x-tenant": "…" },
      "compat": { /* per-model / per-provider quirk overrides */ },
      "models": [ { "id": "…", "contextWindow": 128000, /* … */ } ]
    }
  }
}
```

`apiKey` also supports the `!command` form: execute the command and use its
stdout as the key (same behavior as TS pi). Catalogs probed from local
providers are sparsely merged with models.json fields such as
`contextWindow` (models.json wins). A model may also set `label` (shown and
searched in `/model` and `tack models`) and `rank` (lower values sort first;
each level adds a five-point fuzzy-search penalty so secondary entries do
not hide strong textual matches).

For `openai-completions` models, these compatibility overrides are available:

| `compat` key | Default | Behavior |
| --- | --- | --- |
| `supportsDeveloperRole` | `true` only for OpenAI's own API | Send the system prompt and mid-conversation system messages as `developer` instead of `system`. Other OpenAI-compatible hosts default to `system`; an explicit value overrides detection. |
| `requiresNonNullAssistantContent` | `false` | Send `""` instead of `null` for replayed assistant messages with no text, such as tool-call-only messages. Enable for proxies that reject null assistant content. |
| `requiresToolsWithToolHistory` | `false` | Send `"tools": []` when tools are disabled but history contains tool calls/results. Only enable for older proxies (for example, older LiteLLM in front of Anthropic) that require the field; vLLM and other servers reject an empty array. |
| `sendSessionAffinityHeaders` | `true` for OpenRouter endpoints, otherwise `false` | Route a conversation to the same provider replica. OpenRouter uses `x-session-id`; `openai` format sends `session_id`, `x-client-request-id`, and `x-session-affinity`; `openai-nosession` omits `session_id`. `cacheRetention: "none"` disables these generated headers. Embedded Baseten models opt in, and existing Fireworks/Cloudflare flags are honored. |
| `sessionAffinityFormat` | `"openrouter"` for OpenRouter, otherwise `"openai"` | Select the header set above. Explicit request headers override generated values case-insensitively. OpenCode/OpenCode Go independently send `x-opencode-session` on every supported API, even with caching disabled. |

For `openai-responses` / `openai-codex-responses` models:

| `compat` key | Default | Behavior |
| --- | --- | --- |
| `supportsStrictMode` | `false` | Send an explicit `strict` field on function tools. Copilot's Responses backends read an omitted field as strict, so its models opt in (ordinary tools then send `strict: false`, tools with JSON-schema constrained sampling `true`). |
| `supportsMidConvoEffort` | `false` | Carry thinking-level changes as `configuration_update` input items instead of the request's `reasoning.effort`, so switching levels keeps the prompt cache. Codex pins the request effort to the transcript's first level; the public APIs keep `medium`. The reply records `providerThinkingLevel` so a later request can replay it. |
| `promptCacheKeyMode` | `"auto"` | `"auto"` keeps the OpenAI-host / long-retention rule (`openai-completions`) or sends while caching is active (`openai-responses`); `"enabled"` also sends it to compatible proxies; `"disabled"` never sends `prompt_cache_key`, for endpoints that reject it. |

For `anthropic-messages` models, `supportsStrictTools` (default `false`) sends
strict JSON-schema tools when a tool opts into constrained sampling; GitHub
Copilot's Claude models opt in.

For `google-generative-ai` / `google-vertex` models, `supportsStrictMode`
overrides the Gemini-version detection: Gemini 3+ (by unanchored model id) would
otherwise get strict schemas plus `functionCallingConfig.mode = "VALIDATED"`.

## Current catalog/provider migrations

- **Azure** uses provider id `azure` for both Responses and Foundry Chat
  Completions models. `azure-openai-responses` remains the Responses **API**
  id and is still accepted when replaying older sessions; new
  `auth.json`/`models.json` entries should use `azure`, while the legacy
  provider id and its stored credentials remain compatible aliases. Endpoint resolution
  honors `AZURE_OPENAI_BASE_URL`, `AZURE_OPENAI_RESOURCE_NAME`, and
  `AZURE_OPENAI_API_VERSION`, normalizing Azure hosts to `/openai/v1`.
  `AZURE_OPENAI_DEPLOYMENT_NAME_MAP=model=deployment,...` changes only the
  request payload's deployment name, not the catalog model id.
- **Kimi Coding** now uses OpenAI Completions at
  `https://api.kimi.com/coding/v1` (device-flow OAuth is unchanged). Custom
  `models.json` entries must use `openai-completions` and include `/v1` in
  `baseUrl`; K3 reasoning-content replay and prompt-cache behavior follow
  the embedded model metadata.
- **Qwen Token Plan** has Team, Team CN, Individual, and Individual CN
  providers. Team/Individual use
  `https://token-plan.maas.qwencloudapi.com/compatible-mode/v1`; CN uses
  `https://token-plan.maas.qianwenaiapi.com/compatible-mode/v1`. Per-plan
  keys take priority over shared regional keys:
  `QWEN_TOKEN_PLAN_TEAM[_CN]_API_KEY` and
  `QWEN_TOKEN_PLAN_INDIVIDUAL[_CN]_API_KEY` before
  `QWEN_TOKEN_PLAN[_CN]_API_KEY`.
- **Gemini** version detection also works for prefixed ids; Gemini 4+
  sends `thinkingLevel` instead of `thinkingBudget`. Copilot usage accepts
  top-level `usage.reasoning_tokens` as well as nested completion details.

## Amazon Bedrock (`bedrock-converse-stream`)

Implemented without the AWS SDK:

- **SigV4 signing** (`bedrock/sigv4.rs`) — verified against the
  known-answer tests from the AWS docs;
- **AWS event-stream binary frame decoding** (`bedrock/eventstream.rs`) —
  CRC-checked, split/coalesce safe;
- **Converse message conversion** (`bedrock/convert.rs`).

**Credential chain** (by priority):

1. `AWS_BEARER_TOKEN_BEDROCK` / `--api-key` (Bearer mode, no SigV4)
2. `AWS_PROFILE` (reads `~/.aws/credentials`)
3. env var triple `AWS_ACCESS_KEY_ID` / `AWS_SECRET_ACCESS_KEY`
   (including `AWS_SESSION_TOKEN`)
4. `AWS_BEDROCK_SKIP_AUTH=1` (fake credentials, local debugging)

**Region/endpoint resolution** (TS `shouldUseExplicitBedrockEndpoint`):
a custom (non-standard) base URL is always used as-is. A standard
`bedrock-runtime.<region>.amazonaws.com` base is pinned only when neither
`AWS_REGION` / `AWS_DEFAULT_REGION` nor an ambient `AWS_PROFILE` is set;
otherwise the endpoint is re-derived from the resolved region so the
env/profile wins over catalog defaults. Region priority: ARN (`:bedrock:`
service) in the model id → `AWS_REGION` / `AWS_DEFAULT_REGION` → region
in a pinned standard base URL → the active profile's `region` in
`~/.aws/config` → default `us-east-1`. Models with an empty base default
to the us-east-1 endpoint (`eu.*` ids to eu-central-1, matching the TS
catalog). The rest of the SDK default chain (IMDS/ECS/SSO/web-identity) is
**not implemented**.

## Google Vertex (`google-vertex`)

Two auth modes:

- **Express API key**: `GOOGLE_CLOUD_API_KEY`;
- **ADC** (full google-auth-library chain):
  1. `GOOGLE_APPLICATION_CREDENTIALS` (service-account JSON → RS256
     JWT-bearer grant);
  2. gcloud common ADC file (`authorized_user` refresh grant, gcloud client
     constants);
  3. GCE metadata server (`Metadata-Flavor: Google`, probed with sub-second
     timeout, fast failure off GCP).

Tokens are cached until near expiry. **project** comes from
`GOOGLE_CLOUD_PROJECT` / `GCLOUD_PROJECT` / SA `project_id` / metadata
server; **location** comes from `GOOGLE_CLOUD_LOCATION` and is required in
ADC mode (TS pi errors without it). `GOOGLE_VERTEX_BASE_URL` overrides the
default endpoint host; a custom `baseUrl` in models.json is used as a
collection-scope base (`/v1` appended unless it already carries a version
segment) and `{location}` templating is not supported — same as TS pi.
The metadata server's base URL can be overridden with
`TACK_GCE_METADATA_URL` (for tests).

## Local providers (zero config)

- **ollama**: default `http://localhost:11434/v1`, overridden by
  `OLLAMA_HOST`; probes `/api/tags` at startup to inject the models of a
  running server.
- **llama.cpp**: default `http://localhost:8080/v1`, overridden by
  `LLAMA_CPP_HOST`; probes `/v1/models`. For models already reported as
  `loaded`, it also queries `/props?model=<id>&autoload=false`; a chat template
  containing `enable_thinking` enables the Qwen chat-template reasoning map.
  Sleeping/unloaded models are not queried, avoiding wake/autoload side effects.

Probing has a ~500ms timeout, fails silently, and is skipped under
`--offline` / `TACK_OFFLINE`. Unknown context windows default to 32k,
overridable per model in models.json. No login or API key needed.

## Model catalog

The embedded catalog (build-time snapshot, 1662 models) is converted from
the published `@earendil-works/pi-ai` package data: context windows, max
tokens, reasoning flags, costs, and per-model `compat` quirks all come from
the catalog. `/models refresh` can pull the latest catalog from npm
(details: [features.md](features.md), the section on online catalog refresh).
