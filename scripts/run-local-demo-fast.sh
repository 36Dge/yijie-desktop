#!/bin/bash
if [[ -e "$HOME/Library/Application Support/ai.yijie.feat178/environment/active-account-cutover.json" || ! -f "$HOME/Library/Application Support/com.yijie.ai/demo-fast-v1/chat/conversations.db" ]]; then
  echo "本机日常入口为易界账号版，请使用 pnpm client:dev。" >&2
  exit 3
fi
set -euo pipefail
# Retired Sorftime inputs are never read, prompted for, or forwarded.
set +x
unset YIJIE_FEAT144_SORFTIME_ACCOUNT_SK YIJIE_FEAT144_SORFTIME_ENABLED YIJIE_FEAT144_HTTPS_PROXY YIJIE_DEMO_FAST_SORFTIME_ENABLED
# Keep the workflow machine credential path out of the preparation processes.
# This launcher never reads or places K_NA itself in an environment variable.
workflow_requested="${YIJIE_WORKFLOW_ENABLED:-}"
workflow_credential_file="${YIJIE_WORKFLOW_CREDENTIAL_FILE:-}"
web_credential_file="${YIJIE_WEB_LOCAL_CREDENTIAL_FILE:-}"
unset YIJIE_WEB_LOCAL_CREDENTIAL_FILE
experts_requested="${YIJIE_EXPERTS_ENABLED:-}"
unset YIJIE_EXPERTS_ENABLED VITE_YIJIE_EXPERTS_ENABLED
unset YIJIE_WORKFLOW_ENABLED YIJIE_WORKFLOW_CREDENTIAL_FILE YIJIE_WORKFLOW_COZE_CREDENTIAL_FILE
unset VITE_YIJIE_WORKFLOW_CREDENTIAL_FILE VITE_YIJIE_WORKFLOW_COZE_CREDENTIAL_FILE

desktop_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
workspace_root="$(cd "$desktop_root/.." && pwd -P)"
host_root="$workspace_root/yijie-agent-host"
codex_runtime_root="${YIJIE_DEMO_FAST_RUNTIME_ROOT:-$host_root/.local/runtime-artifacts/feat-136-b2b20e2fc4a0}"
host_binary="$host_root/.local/bin/yijie-agent-host"
codex_binary="$codex_runtime_root/codex"
codex_manifest="$codex_runtime_root/runtime-manifest.json"
runtime_binary_sha256="4efe16d2848680752cf9aacf4c17741ab2eeb7415894a66c2bb03652b00a322d"
runtime_manifest_sha256="1cfa2e0a139b2213f4d29b1efeed71d4810110ac865f0bcbd931ff33b0062c1b"
provider_key_file="${YIJIE_DEMO_FAST_PROVIDER_KEY_FILE:-$host_root/.local/secrets/minimax-api-key}"
runtime_root="$desktop_root/.local/demo-fast"
host_home="$runtime_root/host-home"
codex_home="$runtime_root/codex-home"
host_port="${YIJIE_DEMO_FAST_HOST_PORT:-18081}"

fail() {
  printf 'local demo startup failed: %s\n' "$1" >&2
  exit 1
}

sha256_file() {
  shasum -a 256 "$1" | awk '{ print $1 }'
}

image_generation_enabled="false"
stable_api_only="false"
packaged_app="false"
development_app="false"
development_preflight="false"
development_ui_bundle="${YIJIE_DEVELOPMENT_UI_BUNDLE:-false}"
[[ "$development_ui_bundle" == "false" || "$development_ui_bundle" == "true" ]] || fail "invalid development UI bundle selector"
expert_profile="daily"
reopen_app="false"
feat134_environment=()
kimi_k31_daily="false"
daily_workflow_requested="$workflow_requested"
# Fixed development client: full daily features/data, no packaged generation.
# The wrapper supplies only canonical fixed output paths and an allowlisted env.
if [[ "${1:-}" == "--development" ]]; then
  development_app="true"
  [[ "${YIJIE_DEVELOPMENT_CLIENT:-}" == "true" && "${CARGO_TARGET_DIR:-}" == "$desktop_root/.local/development/target" && "${YIJIE_WORKER_TARGET_DIR:-}" == "$desktop_root/.local/development/worker-target" ]] || fail "use pnpm client:dev for the fixed development client"
  [[ -z "${YIJIE_FEAT164_PRIMARY_GENERATION:-}" && -z "${YIJIE_FEAT164_DAILY_BINDING_FILE:-}" ]] || fail "development cannot select a packaged generation"
  if [[ "${YIJIE_FEAT172_MEDIA_METER:-false}" == "true" ]]; then
    [[ "$development_ui_bundle" == "true" && "${YIJIE_FEAT170_TOOL_SEARCH:-false}" == "true" && "${YIJIE_FEAT171_DOCUMENT_METER:-false}" == "false" && "${YIJIE_FEAT170_TOOL_SEARCH_METER:-false}" == "false" && "${YIJIE_PERMISSION_VERIFICATION_BASE_URL:-}" == "http://127.0.0.1:18083/v1" ]] || fail "media acceptance requires start-ui and the fixed meter"
  elif [[ "${YIJIE_FEAT171_DOCUMENT_METER:-false}" == "true" ]]; then
    [[ "$development_ui_bundle" == "true" && "${YIJIE_FEAT171_DOCUMENT_RUNTIME:-false}" == "true" && "${YIJIE_FEAT170_TOOL_SEARCH_METER:-false}" == "false" && "${YIJIE_PERMISSION_VERIFICATION_BASE_URL:-}" == "http://127.0.0.1:18083/v1" ]] || fail "document acceptance requires start-ui and the fixed meter"
  elif [[ "${YIJIE_FEAT170_TOOL_SEARCH_METER:-false}" == "true" ]]; then
    [[ "$development_ui_bundle" == "true" && "${YIJIE_FEAT170_TOOL_SEARCH:-false}" == "true" && "${YIJIE_PERMISSION_VERIFICATION_BASE_URL:-}" == "http://127.0.0.1:18083/v1" ]] || fail "tool-search acceptance requires start-ui and the fixed meter"
  else
    [[ "${YIJIE_FEAT170_TOOL_SEARCH_METER:-false}" == "false" && -z "${YIJIE_PERMISSION_VERIFICATION_BASE_URL:-}" ]] || fail "development cannot select an observation transport"
  fi
  shift
elif [[ "${YIJIE_DEVELOPMENT_CLIENT:-false}" != "false" ]]; then
  fail "development requires its explicit canonical selector"
fi
[[ "$development_ui_bundle" == "false" || "$development_app" == "true" ]] || fail "UI bundle requires the canonical development entry"
[[ "${YIJIE_FEAT170_TOOL_SEARCH_METER:-false}" == "false" || "$development_app" == "true" ]] || fail "tool-search meter requires the canonical development entry"
[[ "${YIJIE_FEAT171_DOCUMENT_METER:-false}" == "false" || "$development_app" == "true" ]] || fail "document meter requires the canonical development entry"
[[ "${YIJIE_FEAT172_MEDIA_METER:-false}" == "false" || "$development_app" == "true" ]] || fail "media meter requires the canonical development entry"
# The ordinary packaged entry keeps the existing stable-only branch intact.
if [[ "$#" -ge 1 && "$1" == "--packaged" ]]; then
  [[ "$development_app" == "false" ]] || fail "development and packaged modes cannot be combined"
  packaged_app="true"
  shift
fi
# Daily K31 is explicit. Preparation builds only; data maintenance is a separate action.
if [[ "$#" -ge 1 && "$1" == "--kimi-k31-daily" ]]; then
  [[ "$packaged_app" == "true" || "$development_app" == "true" ]] || fail "daily Kimi requires packaged or fixed development mode"
  [[ "${YIJIE_FEAT164_QUALIFICATION:-false}" == "false" ]] || fail "daily and qualification profiles cannot be mixed"
  kimi_k31_daily="true"
  export YIJIE_FEAT164_DAILY=true
  [[ "${YIJIE_KIMI_K31_CALL_SURFACES:-media}" == "media" ]] || fail "daily Kimi preserves the full media profile"
  export YIJIE_KIMI_K31_CALL_SURFACES=media
  shift
  set -- --kimi-k31-pro "$@"
elif [[ "${YIJIE_FEAT164_DAILY:-false}" != "false" ]]; then
  fail "daily Kimi requires its explicit canonical selector"
fi
# Fixed offline qualification identity; legacy and candidate share only this root.
feat164_qualification="false"
if [[ "$#" -ge 1 && "$1" == "--feat164-qualification" ]]; then
  [[ "$packaged_app" == "true" ]] || fail "qualification requires --packaged"
  [[ -z "${TAURI_CONFIG:-}" ]] || fail "qualification rejects ambient Tauri config"
  [[ "${YIJIE_PERMISSION_VERIFICATION_BASE_URL:-}" == "http://127.0.0.1:18083/v1" ]] || fail "qualification requires the fixed loopback provider"
  feat164_qualification="true"
  export YIJIE_FEAT164_QUALIFICATION=true
  export YIJIE_FEAT155_SCHEDULED_CANDIDATE=true YIJIE_FEAT155_SCHEDULED_DAILY=false
  export YIJIE_CHAT_MODELS_ENABLED=true YIJIE_MARKET_CONNECTORS_ENABLED=false YIJIE_ARTIFACT_MEDIA_ENABLED=false
  workflow_requested="false"
  experts_requested="false"
  host_port="${YIJIE_DEMO_FAST_HOST_PORT:-18086}"
  shift
elif [[ "${YIJIE_FEAT164_QUALIFICATION:-false}" != "false" ]]; then
  fail "qualification requires its explicit canonical selector"
fi
# FEAT-172 retires the native image product entry. The fixed development
# media profile automatically assembles the application-owned MCP service.
[[ "${1:-}" != "--host-images" ]] || fail "native image entry retired; use pnpm client:dev"
[[ "${YIJIE_FEAT168_HOST_IMAGES:-false}" == false ]] || fail "native image generation is retired"
unset YIJIE_FEAT168_DAILY_IMAGES
export YIJIE_FEAT168_HOST_IMAGES=false
# FEAT-169 is the current fixed development profile, not a packaged release flag.
export YIJIE_FEAT169_NATIVE_TOOLS=false
if [[ "$development_app" == true && "$kimi_k31_daily" == true ]]; then
  export YIJIE_FEAT169_NATIVE_TOOLS=true
  node "$desktop_root/scripts/native-tools-expert-source.mjs" --prepare
fi

# Only the paired development client can answer native questions.
if [[ "$YIJIE_FEAT169_NATIVE_TOOLS" == true ]]; then
  export YIJIE_FEAT169_INTERACTION_TOOLS="${YIJIE_FEAT169_INTERACTION_TOOLS:-true}"
  [[ "$YIJIE_FEAT169_INTERACTION_TOOLS" == true || "$YIJIE_FEAT169_INTERACTION_TOOLS" == false ]] || fail "invalid interaction tool flag"
else
  export YIJIE_FEAT169_INTERACTION_TOOLS=false
fi
export VITE_YIJIE_INTERACTION_TOOLS="$YIJIE_FEAT169_INTERACTION_TOOLS"
export YIJIE_FEAT174_NATIVE_SKILLS="${YIJIE_FEAT174_NATIVE_SKILLS:-false}"
[[ "$YIJIE_FEAT174_NATIVE_SKILLS" == true || "$YIJIE_FEAT174_NATIVE_SKILLS" == false ]] || fail "invalid native Skill selector"
if [[ "$YIJIE_FEAT174_NATIVE_SKILLS" == true ]]; then
  [[ "$development_app" == true && "$YIJIE_FEAT169_NATIVE_TOOLS" == true && "$YIJIE_FEAT169_INTERACTION_TOOLS" == true ]] || fail "native Skills require the paired development Runtime"
  node "$desktop_root/scripts/sync-native-skill-resources.mjs" --check
fi
export VITE_YIJIE_FEAT174_NATIVE_SKILLS="$YIJIE_FEAT174_NATIVE_SKILLS"
# Keep the compatible reader when discovery is disabled; the flag only changes
# the ordinary-thread model catalogue, never silently downgrades saved history.
export YIJIE_FEAT170_TOOL_SEARCH_RUNTIME="$YIJIE_FEAT169_INTERACTION_TOOLS"
# Search is only admitted by the paired ordinary-chat candidate.
if [[ "$YIJIE_FEAT169_INTERACTION_TOOLS" == true ]]; then
  export YIJIE_FEAT170_TOOL_SEARCH="${YIJIE_FEAT170_TOOL_SEARCH:-true}"
  [[ "$YIJIE_FEAT170_TOOL_SEARCH" == true || "$YIJIE_FEAT170_TOOL_SEARCH" == false ]] || fail "invalid tool search flag"
else
  [[ "${YIJIE_FEAT170_TOOL_SEARCH:-false}" == false ]] || fail "tool search requires interaction tools"
  export YIJIE_FEAT170_TOOL_SEARCH=false
fi


# FEAT-164 uses the same canonical bootstrap with a separate app identity and
# data/binary roots. Prepare-only builds the reviewable candidate without launch.
kimi_k31_candidate="false"
prepare_only="false"
migrate_isolated_k3="false"
migrate_daily_k3="false"
if [[ "$#" -ge 1 && "$1" == "--kimi-k31-pro" ]]; then
  [[ "$packaged_app" == "true" || "$development_app" == "true" ]] || fail "Kimi candidate requires packaged or fixed development mode"
  kimi_k31_candidate="true"
  export YIJIE_KIMI_K31_PRO_CANDIDATE=true VITE_YIJIE_KIMI_K31_PRO_CANDIDATE=true
  export YIJIE_FEAT155_SCHEDULED_CANDIDATE=true YIJIE_FEAT155_SCHEDULED_DAILY=false
  export YIJIE_MARKET_CONNECTORS_ENABLED=false YIJIE_ARTIFACT_MEDIA_ENABLED=false
  workflow_requested="false"
  case "${YIJIE_KIMI_K31_CALL_SURFACES:-ordinary}" in
    ordinary) experts_requested="false" ;;
    market) export YIJIE_MARKET_CONNECTORS_ENABLED=true; experts_requested="false" ;;
    experts) export YIJIE_MARKET_CONNECTORS_ENABLED=true; experts_requested="true" ;;
    media) export YIJIE_MARKET_CONNECTORS_ENABLED=true YIJIE_ARTIFACT_MEDIA_ENABLED=true; experts_requested="true" ;;
    *) fail "invalid FEAT-164 call surface profile" ;;
  esac
  export YIJIE_KIMI_K31_CALL_SURFACES="${YIJIE_KIMI_K31_CALL_SURFACES:-ordinary}"
  if [[ "$experts_requested" == "true" ]]; then expert_profile="default"; fi
  if [[ "$kimi_k31_daily" == "true" ]]; then
    export YIJIE_FEAT155_SCHEDULED_CANDIDATE=false YIJIE_FEAT155_SCHEDULED_DAILY=true
    workflow_requested="${daily_workflow_requested:-true}"
    expert_profile="daily"
    export YIJIE_KIMI_K31_ALLOW_MANAGED_PREDECESSOR="${YIJIE_KIMI_K31_ALLOW_MANAGED_PREDECESSOR:-true}"
  fi
  host_port="${YIJIE_DEMO_FAST_HOST_PORT:-18086}"
  if [[ "$kimi_k31_daily" == "true" ]]; then host_port="${YIJIE_DEMO_FAST_HOST_PORT:-18081}"; fi
  shift
  if [[ "$#" -ge 1 && "$1" == "--prepare-only" ]]; then prepare_only="true"; shift; fi
  if [[ "$#" -ge 1 && "$1" == "--migrate-isolated-k3" ]]; then
    [[ "$kimi_k31_daily" == "false" ]] || fail "daily profile requires its daily maintenance action"
    [[ "$prepare_only" == "false" ]] || fail "migration cannot be combined with prepare-only"
    migrate_isolated_k3="true"
    shift
  fi
  if [[ "$#" -ge 1 && "$1" == "--migrate-daily-k3" ]]; then
    [[ "$kimi_k31_daily" == "true" && "$prepare_only" == "false" ]] || fail "daily maintenance requires the daily profile without prepare-only"
    migrate_daily_k3="true"
    shift
  fi
elif [[ "${YIJIE_KIMI_K31_PRO_CANDIDATE:-false}" != "false" ]]; then
  fail "Kimi candidate flag requires its explicit canonical entry"
fi
if [[ "$feat164_qualification" == "true" && "$kimi_k31_candidate" == "false" ]]; then
  export YIJIE_KIMI_K31_PRO_CANDIDATE=false VITE_YIJIE_KIMI_K31_PRO_CANDIDATE=false
  unset YIJIE_KIMI_K31_CALL_SURFACES
  if [[ "$#" -ge 1 && "$1" == "--prepare-only" ]]; then prepare_only="true"; shift; fi
fi
# A fixed acceptance profile isolates new content from retained conversations.
# It changes deployment identity/roots only; all source and install gates remain.
if [[ "$#" -ge 1 && "$1" == "--experts-local" ]]; then
  [[ "$experts_requested" == "true" ]] || fail "expert isolation requires explicit YIJIE_EXPERTS_ENABLED=true"
  expert_profile="default"
  shift
elif [[ "$#" -ge 1 && ( "$1" == "--experts-content-v011" || "$1" == "--experts-content-v012" || "$1" == "--experts-content-v013" ) ]]; then
  [[ "$experts_requested" == "true" ]] || fail "content isolation requires explicit YIJIE_EXPERTS_ENABLED=true"
  expert_profile="${1#--experts-}"
  shift
fi
if [[ "$#" == "1" && "$1" == "--preflight-only" ]]; then
  [[ "$development_app" == "true" ]] || fail "preflight requires the fixed development client"
  development_preflight="true"
  shift
fi
if [[ "$#" == "1" && "$1" == "--reopen" ]]; then
  [[ "$packaged_app" == "true" && ( "$experts_requested" != "false" || "$kimi_k31_candidate" == "true" || "$feat164_qualification" == "true" ) ]] || fail "--reopen requires an enabled packaged profile"
  reopen_app="true"
  shift
fi
case "$#" in
  0) ;;
  1)
    [[ "$1" == "--stable-api-only" ]] || fail "unsupported arguments; expected no arguments or --stable-api-only"
    image_generation_enabled="false"
    stable_api_only="true"
    runtime_root="$desktop_root/.local/feat131-stable"
    host_home="$runtime_root/host-home"
    codex_home="$runtime_root/codex-home"
    feat134_environment=(
      YIJIE_FEAT134_STREAMING_ENABLED=true
      VITE_YIJIE_FEAT134_STREAMING_ENABLED=true
      YIJIE_FEAT136_COMMAND_TOOL_ITEMS_ENABLED=true
      VITE_YIJIE_FEAT136_EXECUTION_ENABLED=true
    )
    ;;
  *) fail "unsupported arguments; expected no arguments or --stable-api-only" ;;
esac

if [[ "$development_app" == "true" ]]; then
  [[ "$kimi_k31_daily" == "true" && "$prepare_only" == "false" && "$reopen_app" == "false" && "$migrate_daily_k3" == "false" && "$migrate_isolated_k3" == "false" && "$workflow_requested" == "true" ]] || fail "fixed development requires the complete daily profile without package/migration actions"
  python3 -B "$desktop_root/scripts/development-client.py" check
  daily_bound_host_home="$desktop_root/.local/demo-fast/host-home"
  daily_bound_codex_home="$desktop_root/.local/demo-fast/codex-home"
  if [[ -n "${YIJIE_MARKET_LOCAL_ACCEPTANCE:-}" ]]; then
    [[ "$development_ui_bundle" == true && -z "${YIJIE_FEAT174_ACCEPTANCE:-}" && "$YIJIE_MARKET_LOCAL_ACCEPTANCE" =~ ^[a-z0-9][a-z0-9-]{0,47}$ ]] || fail "invalid local market acceptance selector"
    daily_bound_host_home="$desktop_root/.local/market-local-acceptance/$YIJIE_MARKET_LOCAL_ACCEPTANCE/host-home"
    daily_bound_codex_home="$desktop_root/.local/market-local-acceptance/$YIJIE_MARKET_LOCAL_ACCEPTANCE/codex-home"
    [[ -d "$daily_bound_host_home" && -d "$daily_bound_codex_home" && ! -L "$daily_bound_host_home" && ! -L "$daily_bound_codex_home" ]] || fail "local market acceptance roots unavailable"
    export YIJIE_BUILTIN_WEB_ENABLED=false
  fi
  if [[ -n "${YIJIE_FEAT174_ACCEPTANCE:-}" ]]; then
    [[ "$development_ui_bundle" == true && "$YIJIE_FEAT174_NATIVE_SKILLS" == true && "$YIJIE_FEAT174_ACCEPTANCE" =~ ^[a-z0-9][a-z0-9-]{0,47}$ ]] || fail "invalid Skill acceptance selector"
    daily_bound_host_home="$desktop_root/.local/skill-market-acceptance/$YIJIE_FEAT174_ACCEPTANCE/host-home"
    daily_bound_codex_home="$desktop_root/.local/skill-market-acceptance/$YIJIE_FEAT174_ACCEPTANCE/codex-home"
    [[ -d "$daily_bound_host_home" && -d "$daily_bound_codex_home" && ! -L "$daily_bound_host_home" && ! -L "$daily_bound_codex_home" ]] || fail "Skill acceptance data roots must be prepared by the canonical entry"
  fi
  provider_key_file="$host_root/.local/secrets/minimax-api-key"
  export YIJIE_KIMI_API_KEY_FILE="$host_root/.local/secrets/kimi-api-key"
  workflow_credential_file="$workspace_root/yijie-infra/environments/local/generated/feat-153/private/k-na.json"
fi

# FEAT-164 D1: preparation has no data authority; use one qualified artifact for D3-D5.
# Resolve before credentials/builds/services. No default empty Host/Runtime Home.
primary_output=""
primary_worker_manifest=""
primary_bundle=""
if [[ -n "${YIJIE_FEAT164_PRIMARY_GENERATION:-}" ]]; then
  [[ "$kimi_k31_daily" == "true" && "$migrate_daily_k3" == "false" && "$migrate_isolated_k3" == "false" ]] || fail "primary requires daily build/open and never migration"
  primary_layout="$(python3 -B "$desktop_root/scripts/feat164_primary.py" layout --generation "$YIJIE_FEAT164_PRIMARY_GENERATION")" || fail "primary generation is not ready"
  primary_paths="$(python3 -c 'import json,sys;v=json.loads(sys.argv[1]);print("\t".join(v[k] for k in ("output_root","target","worker_target","worker_manifest","bundle")))' "$primary_layout")"
  IFS=$'\t' read -r primary_output primary_target primary_worker_target primary_worker_manifest primary_bundle <<< "$primary_paths"
  [[ "${CARGO_TARGET_DIR:-}" == "$primary_target" && "${YIJIE_WORKER_TARGET_DIR:-}" == "$primary_worker_target" ]] || fail "primary output environment differs"
  python3 -B - "$primary_layout" <<'PY'
import json, os, sys
value = json.loads(sys.argv[1]).get("build_cache", {}).get("directories", {})
for component, variable in {"desktop": "CARGO_BUILD_BUILD_DIR", "worker": "YIJIE_WORKER_BUILD_DIR", "artifact": "YIJIE_ARTIFACT_BUILD_DIR"}.items():
    if os.environ.get(variable) != value.get(component):
        raise SystemExit("primary intermediate cache environment differs")
PY
fi
if [[ "$kimi_k31_daily" == "true" && "$prepare_only" != "true" && "$development_app" == "false" ]]; then
  [[ "$reopen_app" == "true" ]] || fail "daily execution requires its prepared artifact and --reopen"
  daily_stage="${YIJIE_FEAT164_DAILY_STAGE:-}"
  if [[ "$migrate_daily_k3" == "true" ]]; then
    [[ "$daily_stage" == "D3" ]] || fail "daily maintenance requires explicit D3 approval"
  else
    [[ "$daily_stage" == "D4" || "$daily_stage" == "D5" ]] || fail "daily launch requires explicit D4 or D5 approval"
  fi
  daily_binding_data="$(python3 -B "$desktop_root/scripts/feat164-daily-deployment.py" resolve --stage "$daily_stage" --desktop-root "$desktop_root")" || fail "daily deployment binding is not ready"
  IFS=$'\t' read -r daily_bound_host_home daily_bound_codex_home provider_key_file daily_kimi_key_file workflow_credential_file daily_binding_sha <<< "$daily_binding_data"
  export YIJIE_KIMI_API_KEY_FILE="$daily_kimi_key_file"
fi

# The normal local entry now uses scheduled storage in the original daily data
# roots. The existing isolated candidate remains an explicit test selection.
# Neither selection is a plan grant or an execution permission.
scheduled_candidate="${YIJIE_FEAT155_SCHEDULED_CANDIDATE:-false}"
[[ "$scheduled_candidate" == "true" || "$scheduled_candidate" == "false" ]] || fail "invalid scheduled candidate selection"
# Workflow creation belongs to the ordinary daily App. Keep isolated profiles
# opt-in and preserve an explicit false rollback, rather than compiling a
# silently disabled creation form whenever the caller omits an environment flag.
workflow_default="false"
if [[ "$stable_api_only" == "false" && "$scheduled_candidate" == "false" && "$expert_profile" == "daily" ]]; then
  workflow_default="true"
fi
workflow_requested="${workflow_requested:-$workflow_default}"
[[ "$workflow_requested" == "true" || "$workflow_requested" == "false" ]] || fail "invalid workflow opt-in"
scheduled_daily_default="true"
if [[ "$scheduled_candidate" == "true" || "$stable_api_only" == "true" ]]; then
  scheduled_daily_default="false"
fi
scheduled_daily="${YIJIE_FEAT155_SCHEDULED_DAILY:-$scheduled_daily_default}"
[[ "$scheduled_daily" == "true" || "$scheduled_daily" == "false" ]] || fail "invalid daily scheduled selection"
if [[ "$scheduled_daily" == "true" ]]; then
  [[ "$scheduled_candidate" == "false" && "$stable_api_only" == "false" ]] || fail "daily scheduled entry cannot select isolated data"
fi
scheduled_enabled="false"
if [[ "$scheduled_candidate" == "true" || "$scheduled_daily" == "true" ]]; then
  scheduled_enabled="true"
  node "$workspace_root/yijie-contracts/scripts/generate-runtime-input-only.mjs" --check
  node "$workspace_root/yijie-contracts/scripts/sync-runtime-input-only.mjs" --check
  candidate_lock="$desktop_root/contracts/runtime-input-only.candidate.json"
  codex_runtime_root="${YIJIE_DEMO_FAST_RUNTIME_ROOT:-$workspace_root/yijie-codex/.yijie/build/input-only/aarch64-apple-darwin}"
  if [[ "$YIJIE_FEAT174_NATIVE_SKILLS" == true ]]; then
    node "$workspace_root/yijie-contracts/scripts/generate-runtime-skill-marketplace.mjs" --check
    candidate_lock="$desktop_root/contracts/runtime-skill-marketplace.candidate.json"
    native_skill_relative="$(node -e 'process.stdout.write(JSON.parse(require("fs").readFileSync(process.argv[1])).runtime_relative_path)' "$candidate_lock")"
    [[ "$native_skill_relative" =~ ^\.yijie/build/native-skill-marketplace-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid native Skill Runtime path"
    codex_runtime_root="$workspace_root/yijie-codex/$native_skill_relative"
  fi
  codex_binary="$codex_runtime_root/codex"
  codex_manifest="$codex_runtime_root/runtime-manifest.json"
  runtime_binary_sha256="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write((v.runtime_artifact ?? v.authority.runtime_artifact).sha256)' "$candidate_lock")"
  runtime_manifest_sha256="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write((v.runtime_manifest_sha256 ?? v.authority.runtime_manifest_sha256))' "$candidate_lock")"
fi
if [[ "$scheduled_candidate" == "true" ]]; then
  [[ "$stable_api_only" == "false" && "$workflow_requested" == "false" ]] || fail "scheduled local candidate requires the ordinary entry without external extensions"
  image_generation_enabled="false"
  runtime_root="$desktop_root/.local/feat155-candidate"
  host_home="$runtime_root/host-home"
  codex_home="$runtime_root/codex-home"
fi
export YIJIE_FEAT155_SCHEDULED_CANDIDATE="$scheduled_candidate"
export YIJIE_FEAT155_SCHEDULED_DAILY="$scheduled_daily"

workflow_environment=()
workflow_tauri_config=()
[[ "$workflow_requested" == "true" || "$workflow_requested" == "false" ]] || fail "invalid workflow opt-in"
# The renderer receives only this public opt-in, including packaged Vite builds.
export VITE_YIJIE_WORKFLOW_ENABLED="$workflow_requested"
if [[ "$workflow_requested" == "true" ]]; then
  workflow_credential_file="${workflow_credential_file:-$workspace_root/yijie-infra/environments/local/generated/feat-153/private/k-na.json}"
  [[ -z "${TAURI_CONFIG:-}" ]] || fail "workflow entry does not accept an ambient Tauri config override"
  [[ "$stable_api_only" != "true" ]] || fail "workflow uses the ordinary main App, not the separate stable entry"
  if [[ "$prepare_only" != "true" && "$migrate_daily_k3" != "true" ]]; then
  [[ "$workflow_credential_file" == /* && -f "$workflow_credential_file" && ! -L "$workflow_credential_file" ]] || fail "workflow credential path must be an existing absolute regular file"
  workflow_file_info="$(stat -f '%u:%Lp:%l:%z' "$workflow_credential_file")" || fail "workflow credential metadata is unavailable"
  IFS=: read -r workflow_file_uid workflow_file_mode workflow_file_links workflow_file_size <<< "$workflow_file_info"
  [[ "$workflow_file_uid" == "$(id -u)" && ( "$workflow_file_mode" == "400" || "$workflow_file_mode" == "600" ) && "$workflow_file_links" == "1" && "$workflow_file_size" -gt 0 && "$workflow_file_size" -le 1024 ]] || fail "workflow credential file must be owner-only and bounded"
  workflow_environment=(YIJIE_WORKFLOW_ENABLED=true "YIJIE_WORKFLOW_CREDENTIAL_FILE=$workflow_credential_file")
  if [[ -n "$web_credential_file" ]]; then
    [[ "$web_credential_file" == /* ]] || fail "absolute native web credential path required"
    workflow_environment+=("YIJIE_WEB_LOCAL_CREDENTIAL_FILE=$web_credential_file")
  fi
  fi
  workflow_tauri_config=(--config src-tauri/tauri.workflow-local.conf.json)
  unset workflow_file_info workflow_file_uid workflow_file_mode workflow_file_links workflow_file_size
fi


# FEAT-152 is part of the completed local Demo. Keep renderer/native admission
# together, including the preflight source checks and the stable bundle build.
export YIJIE_ENV=local
export YIJIE_LOCAL_PROFILE=demo_fast
export YIJIE_RUNTIME_PERMISSIONS_ENABLED=true
export VITE_YIJIE_RUNTIME_PERMISSIONS_ENABLED=true
# FEAT-156 local candidate. No renderer receives provider credentials.
chat_models_default="$scheduled_enabled" # Current canonical local entry uses the qualified model family; stable/explicit rollback stays separate.
chat_models_enabled="${YIJIE_CHAT_MODELS_ENABLED:-$chat_models_default}"
[[ "$chat_models_enabled" == "true" || "$chat_models_enabled" == "false" ]] || fail "invalid chat model selection"
export YIJIE_CHAT_MODELS_ENABLED="$chat_models_enabled"
export VITE_YIJIE_CHAT_MODELS_ENABLED="$chat_models_enabled"
# New input metadata is sent only by the source-verified current candidate.
export VITE_YIJIE_NATIVE_SKILL_INPUT_ENABLED=false
if [[ "$chat_models_enabled" == "true" ]]; then
  [[ "$scheduled_enabled" == "true" && "$stable_api_only" == "false" ]] || fail "chat models require the current scheduled native runtime"
  if [[ "$kimi_k31_candidate" == "true" ]]; then
    python3 "$host_root/scripts/sync-kimi-k31-pro-contracts.py" --commit 05bbf1b59826ae67c33d4757ed6a34c6492478a7 --check
    node "$workspace_root/yijie-contracts/scripts/generate-runtime-kimi-k31-pro.mjs" --check
    candidate_lock="$desktop_root/contracts/runtime-kimi-k31-pro.candidate.json"
    export VITE_YIJIE_NATIVE_SKILL_INPUT_ENABLED=true
    codex_runtime_root="$workspace_root/yijie-codex/.yijie/build/native-public-messages-r3/aarch64-apple-darwin"
    if [[ "$YIJIE_FEAT169_NATIVE_TOOLS" == true ]]; then
      node "$workspace_root/yijie-contracts/scripts/generate-runtime-native-tools.mjs" --check
      candidate_lock="$desktop_root/contracts/runtime-native-tools.candidate.json"
      native_tools_relative="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write(v.runtime_relative_path)' "$candidate_lock")"
      [[ "$native_tools_relative" =~ ^\.yijie/build/native-tools-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid native tool artifact path"
      codex_runtime_root="$workspace_root/yijie-codex/$native_tools_relative"
    fi
    if [[ "$YIJIE_FEAT169_INTERACTION_TOOLS" == true ]]; then
      node "$workspace_root/yijie-contracts/scripts/generate-runtime-interaction-tools.mjs" --check
      node "$workspace_root/yijie-contracts/scripts/generate-user-input.mjs" --check
      candidate_lock="$desktop_root/contracts/runtime-interaction-tools.candidate.json"
      interaction_relative="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write(v.runtime_relative_path)' "$candidate_lock")"
      [[ "$interaction_relative" =~ ^\.yijie/build/interaction-tools-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid interaction tool artifact path"
      codex_runtime_root="$workspace_root/yijie-codex/$interaction_relative"
    fi
    if [[ "$YIJIE_FEAT170_TOOL_SEARCH_RUNTIME" == true ]]; then
      node "$workspace_root/yijie-contracts/scripts/generate-runtime-tool-search.mjs" --check
      candidate_lock="$desktop_root/contracts/runtime-tool-search.candidate.json"
      tool_search_relative="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write(v.runtime_relative_path)' "$candidate_lock")"
      [[ "$tool_search_relative" =~ ^\.yijie/build/tool-search-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid tool search artifact path"
      codex_runtime_root="$workspace_root/yijie-codex/$tool_search_relative"
    fi
  else
  node "$workspace_root/yijie-contracts/scripts/generate-runtime-chat-models.mjs" --check
  node "$workspace_root/yijie-contracts/scripts/sync-runtime-chat-models.mjs" --check
  candidate_lock="$desktop_root/contracts/runtime-chat-models.candidate.json"
  codex_runtime_root="${YIJIE_DEMO_FAST_RUNTIME_ROOT:-$workspace_root/yijie-codex/.yijie/build/chat-models-web-sources/aarch64-apple-darwin}"
  fi
  # The document Runtime includes the preceding interaction/tool-search chain.
  # Select it last so those base profiles cannot overwrite this paired runtime.
  if [[ "${YIJIE_FEAT171_DOCUMENT_RUNTIME:-false}" == true ]]; then
    node "$workspace_root/yijie-contracts/scripts/generate-runtime-documents.mjs" --check
    candidate_lock="$desktop_root/contracts/runtime-documents.candidate.json"
    document_relative="$(node -e 'process.stdout.write(JSON.parse(require("fs").readFileSync(process.argv[1])).runtime_relative_path)' "$candidate_lock")"
    [[ "$document_relative" =~ ^\.yijie/build/document-runtime-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid document Runtime path"
    codex_runtime_root="$workspace_root/yijie-codex/$document_relative"
  fi
  if [[ "$YIJIE_FEAT174_NATIVE_SKILLS" == true ]]; then
    node "$workspace_root/yijie-contracts/scripts/generate-runtime-skill-marketplace.mjs" --check
    candidate_lock="$desktop_root/contracts/runtime-skill-marketplace.candidate.json"
    native_skill_relative="$(node -e 'process.stdout.write(JSON.parse(require("fs").readFileSync(process.argv[1])).runtime_relative_path)' "$candidate_lock")"
    [[ "$native_skill_relative" =~ ^\.yijie/build/native-skill-marketplace-v1/[a-f0-9]{64}/aarch64-apple-darwin$ ]] || fail "invalid native Skill Runtime path"
    codex_runtime_root="$workspace_root/yijie-codex/$native_skill_relative"
  fi
  codex_binary="$codex_runtime_root/codex"
  codex_manifest="$codex_runtime_root/runtime-manifest.json"
  runtime_binary_sha256="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write((v.runtime_artifact ?? v.authority.runtime_artifact).sha256)' "$candidate_lock")"
  runtime_manifest_sha256="$(node -e 'const v=JSON.parse(require("fs").readFileSync(process.argv[1]));process.stdout.write((v.runtime_manifest_sha256 ?? v.authority.runtime_manifest_sha256))' "$candidate_lock")"
  # Unset selects the managed default; explicitly empty means not configured.
  if [[ -z "${YIJIE_KIMI_API_KEY_FILE+x}" && -f "$host_root/.local/secrets/kimi-api-key" ]]; then
    export YIJIE_KIMI_API_KEY_FILE="$host_root/.local/secrets/kimi-api-key"
  fi
  if [[ "$scheduled_candidate" == "true" ]]; then
    runtime_root="$desktop_root/.local/feat156-candidate"
    host_home="$runtime_root/host-home"
    codex_home="$runtime_root/codex-home"
  fi
  if [[ "$kimi_k31_candidate" == "true" ]]; then
    node "$workspace_root/yijie-contracts/scripts/generate-chat-models-v2.mjs" --check
    runtime_root="$desktop_root/.local/feat164-kimi-k31"
    host_home="$runtime_root/host-home"
    codex_home="$runtime_root/codex-home"
    host_binary="$runtime_root/bin/yijie-agent-host"
  else
  node "$workspace_root/yijie-contracts/scripts/generate-chat-models.mjs" --check
  node "$workspace_root/yijie-contracts/scripts/sync-chat-models.mjs" --check
  fi
fi

if [[ "$kimi_k31_daily" == "true" ]]; then
  runtime_root="${primary_output:-$desktop_root/.local/feat164-daily}"
  if [[ "$development_app" == "true" ]]; then runtime_root="$desktop_root/.local/development"; fi
  # This is an artifact root only; prepare-only does not create data Homes.
  host_home="${daily_bound_host_home:-}"
  codex_home="${daily_bound_codex_home:-}"
  host_binary="$runtime_root/bin/yijie-agent-host"
fi
if [[ "$feat164_qualification" == "true" ]]; then
  runtime_root="$desktop_root/.local/feat164-qualification"
  host_home="$runtime_root/host-home"
  codex_home="$runtime_root/codex-home"
  host_binary="$runtime_root/bin/yijie-agent-host"
fi
# FEAT-157 belongs to the normal daily client. Keep stable, legacy-model and
# isolated qualification profiles opt-in, and preserve an explicit false rollback.
# It selects the Native-owned market Host/worker path; it is not an execution grant.
export YIJIE_ARTIFACT_MEDIA_ENABLED="${YIJIE_ARTIFACT_MEDIA_ENABLED:-$chat_models_enabled}"
[[ "$YIJIE_ARTIFACT_MEDIA_ENABLED" == "true" || "$YIJIE_ARTIFACT_MEDIA_ENABLED" == "false" ]] || fail "invalid artifact media profile"
market_connectors_default="false"
if [[ "$scheduled_daily" == "true" && "$chat_models_enabled" == "true" ]]; then
  market_connectors_default="true"
fi
market_connectors_enabled="${YIJIE_MARKET_CONNECTORS_ENABLED:-$market_connectors_default}"
[[ "$market_connectors_enabled" == "true" || "$market_connectors_enabled" == "false" ]] || fail "invalid market connector selection"
export YIJIE_MARKET_CONNECTORS_ENABLED="$market_connectors_enabled"
export VITE_YIJIE_MARKET_CONNECTORS_ENABLED="$market_connectors_enabled"
# FEAT-158 daily activation preserves the existing identity and all data roots.
# Explicit isolated profiles and false rollback retain their previous boundaries.
experts_default="false"
if [[ "$scheduled_daily" == "true" && "$chat_models_enabled" == "true" && "$market_connectors_enabled" == "true" ]]; then
  experts_default="true"
fi
experts_requested="${experts_requested:-$experts_default}"
[[ "$experts_requested" == "true" || "$experts_requested" == "false" ]] || fail "invalid expert selection"
if [[ "$reopen_app" == "true" && "$experts_requested" != "true" && "$kimi_k31_candidate" != "true" && "$feat164_qualification" != "true" ]]; then
  fail "--reopen requires an enabled packaged expert profile"
fi
# Host market admission excludes the legacy FEAT-128 dynamic-tool profile.
# Keep that profile available through the explicit connector rollback above.
if [[ "$market_connectors_enabled" == "true" ]]; then
  image_generation_enabled="false"
fi
if [[ "$market_connectors_enabled" == "true" ]]; then
  [[ "$chat_models_enabled" == "true" && "$stable_api_only" == "false" ]] || fail "market connectors require the current native runtime"
  node "$workspace_root/yijie-contracts/scripts/generate-market-connectors.mjs" --check
  node "$workspace_root/yijie-contracts/scripts/sync-market-connectors.mjs" --consumer=desktop --check
  if [[ "$kimi_k31_candidate" == "true" ]]; then
    node "$desktop_root/scripts/feat164-market-catalog.mjs" --check
  else
    node "$desktop_root/scripts/sync-market-catalog.mjs" --check
  fi
  if [[ "$kimi_k31_candidate" == "true" ]]; then
    node "$desktop_root/scripts/check-market-call-surfaces.mjs" --check
  else
    node "$workspace_root/yijie-contracts/scripts/sync-market-selection.mjs" --consumer=desktop --check
    node "$workspace_root/yijie-contracts/scripts/sync-market-host.mjs" --consumer=desktop --check
  fi
  node "$workspace_root/yijie-contracts/scripts/sync-market-provider.mjs" --consumer=desktop --check
  if [[ "$reopen_app" == "true" ]]; then
    python3 "$workspace_root/yijie-connectors/scripts/check-worker-source.py"
  else
    if [[ "$experts_requested" == "true" && "$kimi_k31_candidate" != "true" && "$packaged_app" == "true" ]]; then
      expert_worker_inputs="$(node "$desktop_root/scripts/expert-packaged-receipt.mjs" --worker-inputs-digest)"
    fi
    if [[ "$kimi_k31_candidate" == "true" ]]; then
      kimi_k31_worker_inputs="$(node "$desktop_root/scripts/expert-packaged-receipt.mjs" --worker-inputs-digest)"
    fi
    if [[ -n "$primary_output" ]]; then
      bash "$workspace_root/yijie-connectors/scripts/build-market-worker.sh" --check-only --output-root "$primary_output/worker"
    else
      bash "$workspace_root/yijie-connectors/scripts/build-market-worker.sh" --check-only
    fi
  fi
  export YIJIE_MARKET_WORKER_MANIFEST="${primary_worker_manifest:-$workspace_root/yijie-connectors/bin/market-worker/current.json}"

fi
market_provider_only="false"
provider_environment=(YIJIE_MODEL_PROVIDER=minimax "YIJIE_MINIMAX_API_KEY_FILE=$provider_key_file")
if [[ "$market_connectors_enabled" == "true" && ! -e "$provider_key_file" ]]; then
  market_provider_only="true"
  image_generation_enabled="false"
  provider_environment=()
fi
# A daily build/maintenance describes the full chat profile without credentials.
# Normal launch still rejects missing providers before any App is started.
if [[ "$kimi_k31_daily" == "true" && ( "$prepare_only" == "true" || "$migrate_daily_k3" == "true" ) ]]; then
  market_provider_only="false"
  provider_environment=()
fi
export YIJIE_MARKET_PROVIDER_ONLY="$market_provider_only"
# FEAT-164's persisted model-v2 candidate requires the chat reader assembly.
# Management-only mode intentionally omits that authority; never weaken it.
if [[ "$kimi_k31_candidate" == "true" && "$market_provider_only" == "true" && "$prepare_only" != "true" && "$migrate_isolated_k3" != "true" && "$migrate_daily_k3" != "true" ]]; then
  fail "FEAT-164 chat launch requires its configured model profile; provider-only management cannot open this candidate. Use --prepare-only for a credential-free build."
fi

# FEAT-158 uses a separately pinned local resource slot in the selected profile;
# selecting it does not start a conversation or issue an execution grant.
[[ "$experts_requested" == "true" || "$experts_requested" == "false" ]] || fail "invalid expert opt-in"
experts_tauri_config=()
export YIJIE_EXPERTS_ENABLED="$experts_requested"
export VITE_YIJIE_EXPERTS_ENABLED="$experts_requested"
if [[ "$experts_requested" == "true" ]]; then
  [[ "$market_connectors_enabled" == "true" && "$chat_models_enabled" == "true" && "$stable_api_only" == "false" ]] || fail "experts require the current local market/model runtime"
  [[ -z "${TAURI_CONFIG:-}" ]] || fail "expert candidate requires its reviewed local resource overlay without ambient config overrides"
  [[ "$workflow_requested" == "false" || "$expert_profile" == "daily" ]] || fail "isolated expert candidates do not share the daily workflow service"
  if [[ "$expert_profile" == "daily" ]]; then
    [[ "$scheduled_daily" == "true" ]] || fail "daily experts require the existing daily data profile"
  fi
  if [[ "$kimi_k31_candidate" == "true" ]]; then
    node "$desktop_root/scripts/check-market-call-surfaces.mjs" --check
  else
    node "$workspace_root/yijie-contracts/scripts/sync-experts.mjs" --consumer=desktop --check
  fi
  expert_resource_sync="$desktop_root/scripts/sync-desktop-expert-resources.mjs"
  if [[ "$kimi_k31_candidate" == "true" ]]; then expert_resource_sync="$desktop_root/scripts/sync-feat164-expert-resources.mjs"; fi
  if [[ "$reopen_app" == "true" ]]; then
    node "$expert_resource_sync" --check
  else
    node "$expert_resource_sync"
  fi
  expert_profile_data="$(node "$desktop_root/scripts/expert-local-profile.mjs" "$expert_profile")" || fail "expert profile is invalid"
  IFS=$'\t' read -r expert_overlay expert_runtime_directory expert_host_port expert_product_name expert_identifier expert_host_binary <<< "$expert_profile_data"
  if [[ "$kimi_k31_candidate" != "true" ]]; then
  [[ -z "${YIJIE_DEMO_FAST_HOST_PORT:-}" || "$YIJIE_DEMO_FAST_HOST_PORT" == "$expert_host_port" ]] || fail "expert candidates require their fixed profile port"
  experts_tauri_config=(--config "$expert_overlay")
  runtime_root="$desktop_root/.local/$expert_runtime_directory"
  host_port="$expert_host_port"
  host_home="$runtime_root/host-home"
  codex_home="$runtime_root/codex-home"
  host_binary="$expert_host_binary"
  else
    # Only resources come from the expert overlay; FEAT-164 keeps its identity,
    # port and isolated roots. Its own receipt covers the worker and resources.
    experts_tauri_config=(--config src-tauri/tauri.feat164-experts.conf.json)
  fi
fi

# Detached source verification may reuse the same existing audited Runtime and
# provider key by absolute path. All original hash/type/protection checks remain.
[[ "$codex_runtime_root" == /* && "$provider_key_file" == /* ]] || fail "Runtime and provider key sources must be absolute paths"
[[ -f "$codex_binary" && -x "$codex_binary" && ! -L "$codex_binary" ]] || fail "Codex Runtime binary is missing"
[[ -f "$codex_manifest" && ! -L "$codex_manifest" ]] || fail "Codex Runtime manifest is missing"
[[ "$(sha256_file "$codex_binary")" == "$runtime_binary_sha256" ]] ||
  fail "Codex Runtime binary differs from the selected pinned artifact"
[[ "$(sha256_file "$codex_manifest")" == "$runtime_manifest_sha256" ]] ||
  fail "Codex Runtime manifest differs from the selected pinned artifact"
if [[ "$market_provider_only" != "true" && "$migrate_isolated_k3" != "true" && "$migrate_daily_k3" != "true" && ! ( "$kimi_k31_daily" == "true" && "$prepare_only" == "true" ) ]]; then
  [[ -f "$provider_key_file" && ! -L "$provider_key_file" ]] || fail "MiniMax provider key file is missing"
fi

# FEAT-134 first verifies its exact Contracts/Host v4 authority. The Skill
# resource chain then retains its independent legacy immutable pins.
cd "$desktop_root"
node scripts/check-native-conversation.mjs --require-committed
node scripts/check-native-mcp.mjs --require-committed
if [[ "${YIJIE_RUNTIME_PERMISSIONS_ENABLED:-false}" == "true" ]]; then
  node "$workspace_root/yijie-contracts/scripts/sync-runtime-approval-choices.mjs" --check
  node "$workspace_root/yijie-contracts/scripts/sync-runtime-native-options.mjs" --check
fi
if [[ "$YIJIE_FEAT169_NATIVE_TOOLS" == true ]]; then
  node scripts/check-native-process.mjs --candidate
else
  node scripts/check-native-process.mjs --require-committed
fi
YIJIE_DESKTOP_CONTRACTS_DIR="$workspace_root/yijie-contracts" \
YIJIE_DESKTOP_AGENT_HOST_DIR="$host_root" \
  node scripts/check-agent-host-v4-contract.mjs
YIJIE_DESKTOP_CONTRACTS_DIR="$workspace_root/yijie-contracts" \
  node scripts/check-approval-retirement.mjs
if [[ "$reopen_app" == "true" ]]; then
  YIJIE_DESKTOP_CONTRACTS_DIR="$workspace_root/yijie-contracts" \
  YIJIE_DESKTOP_AGENT_HOST_DIR="$host_root" \
    node scripts/sync-desktop-skill-resources.mjs --channel local-development --check --skip-package
else
  YIJIE_DESKTOP_CONTRACTS_DIR="$workspace_root/yijie-contracts" \
  YIJIE_DESKTOP_AGENT_HOST_DIR="$host_root" \
    pnpm skills:sync:local
  if [[ "$kimi_k31_daily" == "true" ]]; then
    mkdir -p "$(dirname "$host_binary")"
    chmod 0700 "$runtime_root"
  else
    mkdir -p "$(dirname "$host_binary")" "$host_home" "$codex_home"
    chmod 0700 "$runtime_root" "$host_home" "$codex_home"
  fi
fi

if lsof -nP -iTCP:"$host_port" -sTCP:LISTEN >/dev/null 2>&1; then
  fail "loopback port $host_port is already in use; close the existing local Demo first"
fi

if [[ "$experts_requested" == "true" && "$kimi_k31_candidate" != "true" && "$packaged_app" == "true" && "$reopen_app" == "false" ]]; then
  expert_build_inputs="$(node scripts/expert-packaged-receipt.mjs --inputs-digest)"
fi
if [[ ( "$kimi_k31_candidate" == "true" || "$feat164_qualification" == "true" ) && "$reopen_app" == "false" && "$development_app" == "false" ]]; then
  kimi_k31_build_inputs="$(node scripts/kimi-k31-packaged-receipt.mjs --inputs-digest)"
fi
if [[ "$reopen_app" == "false" ]]; then
  # All source/generated/runtime/worker/toolchain gates precede compilation.
  if [[ "$scheduled_enabled" == "true" ]]; then
    node --input-type=module -e 'import {verifyScheduledHostCandidate} from "./scripts/scheduled-host-build-candidate.mjs"; await verifyScheduledHostCandidate(process.cwd(), process.argv[1], process.argv[2]);' "$workspace_root/yijie-contracts" "$host_root"
  fi
  if [[ "$development_preflight" == "true" ]]; then
    printf 'DAILY PREFLIGHT: canonical source, contract, Runtime and resource checks passed; no service or client started.\n'
    exit 0
  fi
  build_worker="true"
  build_host="true"
  build_media="true"
  if [[ "$development_app" == "true" ]]; then
    component_actions="$(python3 -B "$desktop_root/scripts/development_preflight.py" sidecars "${YIJIE_DEVELOPMENT_STARTUP_ID:-}")" || fail "component build plan is unavailable"
    read -r build_worker build_host build_media <<< "$component_actions"
  fi
  if [[ "$market_connectors_enabled" == "true" && "$build_worker" == "true" ]]; then
    if [[ -n "$primary_output" ]]; then
      bash "$workspace_root/yijie-connectors/scripts/build-market-worker.sh" --output-root "$primary_output/worker"
    else
      bash "$workspace_root/yijie-connectors/scripts/build-market-worker.sh"
    fi
  fi
  if [[ "$development_app" == "true" ]]; then
    (cd "$workspace_root/yijie-api" && go build -trimpath -o "$(dirname "$host_binary")/yijie-turn-credits" ./cmd/turn-credits)
    workflow_environment+=("YIJIE_CREDIT_DSN_FILE=$workspace_root/yijie-infra/environments/local/generated/builtin-web/postgres-dsn")
  fi
  if [[ "$build_host" == "true" ]]; then
  (
    cd "$host_root"
    go build -trimpath -o "$host_binary" ./cmd/desktop-host
  )
  fi
  if [[ "$development_app" == "true" ]]; then
    printf 'DAILY COMPONENTS: worker build=%s; host build=%s; media build=%s\n' "$build_worker" "$build_host" "$build_media"
  fi
fi

if [[ "${YIJIE_ARTIFACT_MEDIA_ENABLED:-false}" == "true" && ( "$kimi_k31_candidate" != "true" || "$reopen_app" == "false" ) && "${build_media:-true}" == "true" ]]; then
  bash "$host_root/scripts/build-artifact-adapter.sh" "$(dirname "$host_binary")"
fi

if lsof -nP -iTCP:"$host_port" -sTCP:LISTEN >/dev/null 2>&1; then
  fail "loopback port $host_port became busy while preparing the local Demo"
fi
if [[ "$scheduled_enabled" == "true" ]]; then
  node --input-type=module -e 'import {verifyScheduledHostCandidate} from "./scripts/scheduled-host-build-candidate.mjs"; await verifyScheduledHostCandidate(process.cwd(), process.argv[1], process.argv[2]);' "$workspace_root/yijie-contracts" "$host_root"
fi

# Reuse Infra's existing lifecycle and authenticated readiness checks. Never
# initialize a new dataset, rebuild services, or bypass recovery gates here.
if [[ "$workflow_requested" == "true" && "$prepare_only" != "true" && "$migrate_daily_k3" != "true" && "$kimi_k31_daily" != "true" ]]; then
  make -C "$workspace_root/yijie-infra" workflow-up
fi

if [[ "$development_app" == "true" ]]; then
  # Both the gateway and the service executor must open this generation of
  # the worker. A running executor cannot adopt a replaced manifest.
  python3 -B "$workspace_root/yijie-infra/scripts/builtin-web-session.py" ensure
  # UI qualification uses the exact daily executable/profile too. Switching
  # between Cargo build and dev profiles changes the linker signing identity
  # and can make existing app-scoped workspace bookmarks unusable.
  launch_command=(node scripts/run-workflow-dev.mjs)
elif [[ "$stable_api_only" == "true" ]]; then
  pnpm tauri:build:demo-fast:stable
  bundle_binary="$desktop_root/src-tauri/target/debug/bundle/macos/易界 AI FEAT-131.app/Contents/MacOS/yijie-desktop"
  [[ -x "$bundle_binary" && ! -L "$bundle_binary" ]] || fail "stable Desktop app bundle is missing"
  launch_command=("$bundle_binary")
elif [[ "$packaged_app" == "true" ]]; then
  if [[ "$reopen_app" == "false" ]]; then
    if [[ "$feat164_qualification" == "true" ]]; then
      qualification_features=()
      if [[ "$kimi_k31_candidate" == "true" ]]; then qualification_features=(--features kimi-k31-pro-candidate); fi
      pnpm tauri:build:demo-fast "${qualification_features[@]+"${qualification_features[@]}"}" "${experts_tauri_config[@]+"${experts_tauri_config[@]}"}" --config src-tauri/tauri.feat164-qualification.conf.json
    elif [[ "$kimi_k31_daily" == "true" ]]; then
      pnpm tauri:build:demo-fast --features kimi-k31-pro-candidate "${workflow_tauri_config[@]+"${workflow_tauri_config[@]}"}" "${experts_tauri_config[@]+"${experts_tauri_config[@]}"}"
    elif [[ "$kimi_k31_candidate" == "true" ]]; then
      pnpm tauri:build:demo-fast --features kimi-k31-pro-candidate "${experts_tauri_config[@]+"${experts_tauri_config[@]}"}" --config src-tauri/tauri.feat164-kimi-k31.conf.json
    else
    pnpm tauri:build:demo-fast "${workflow_tauri_config[@]+"${workflow_tauri_config[@]}"}" "${experts_tauri_config[@]+"${experts_tauri_config[@]}"}"
    fi
  fi
  bundle_binary="$desktop_root/src-tauri/target/debug/bundle/macos/易界 AI.app/Contents/MacOS/yijie-desktop"
  if [[ -n "$primary_bundle" ]]; then bundle_binary="$primary_bundle/Contents/MacOS/yijie-desktop"; fi
  if [[ "$kimi_k31_candidate" == "true" && "$kimi_k31_daily" == "false" ]]; then bundle_binary="$desktop_root/src-tauri/target/debug/bundle/macos/易界 AI FEAT-164.app/Contents/MacOS/yijie-desktop"; fi
  if [[ "$experts_requested" == "true" && "$kimi_k31_candidate" != "true" ]]; then
    bundle_binary="$desktop_root/src-tauri/target/debug/bundle/macos/$expert_product_name.app/Contents/MacOS/yijie-desktop"
  fi
  if [[ "$feat164_qualification" == "true" ]]; then bundle_binary="$desktop_root/src-tauri/target/debug/bundle/macos/易界 AI FEAT-164 验收.app/Contents/MacOS/yijie-desktop"; fi
  [[ -x "$bundle_binary" && ! -L "$bundle_binary" ]] || fail "Desktop app bundle is missing"
  launch_command=("$bundle_binary")
else
  if [[ "$workflow_requested" == "true" ]]; then
    launch_command=(node scripts/run-workflow-dev.mjs)
  else
    launch_command=(pnpm exec tauri dev --config src-tauri/tauri.demo-fast.conf.json "${experts_tauri_config[@]+"${experts_tauri_config[@]}"}")
  fi
fi

if lsof -nP -iTCP:"$host_port" -sTCP:LISTEN >/dev/null 2>&1; then
  fail "loopback port $host_port became busy while preparing the local Demo"
fi
if [[ "$scheduled_enabled" == "true" ]]; then
  node --input-type=module -e 'import {verifyScheduledHostCandidate} from "./scripts/scheduled-host-build-candidate.mjs"; await verifyScheduledHostCandidate(process.cwd(), process.argv[1], process.argv[2]);' "$workspace_root/yijie-contracts" "$host_root"
fi

if [[ "$experts_requested" == "true" && "$kimi_k31_candidate" != "true" && "$packaged_app" == "true" ]]; then
  if [[ "$reopen_app" == "true" ]]; then
    node scripts/expert-packaged-receipt.mjs --check "$expert_profile" "$codex_binary" "$codex_manifest" "$YIJIE_MARKET_WORKER_MANIFEST"
  else
    node scripts/expert-packaged-receipt.mjs --record "$expert_profile" "$codex_binary" "$codex_manifest" "$YIJIE_MARKET_WORKER_MANIFEST" "$expert_build_inputs" "$expert_worker_inputs"
  fi
fi

if [[ ( "$kimi_k31_candidate" == "true" || "$feat164_qualification" == "true" ) && "$development_app" == "false" ]]; then
  if [[ "$reopen_app" == "true" ]]; then
    node scripts/kimi-k31-packaged-receipt.mjs --check "$codex_binary" "$codex_manifest"
  else
    node scripts/kimi-k31-packaged-receipt.mjs --record "$codex_binary" "$codex_manifest" "$kimi_k31_build_inputs" "${kimi_k31_worker_inputs:-}"
  fi
fi


# Daily readiness is checked only after the exact bundle receipt, never repaired.
if [[ "$development_app" == "true" ]]; then
  python3 -B "$desktop_root/scripts/development-client.py" ready
  if [[ "$development_ui_bundle" == "true" ]]; then
    if [[ -n "${YIJIE_FEAT174_ACCEPTANCE:-}" ]]; then
      printf 'Skill UI qualification: canonical development bundle, separate Native/Host/Runtime data; daily data retained.\n'
    else
      printf 'Local UI qualification: standard debug bundle, original daily Homes, no published application overwritten.\n'
    fi
  else
    printf 'Fixed development client: live frontend, original daily data, incremental native build.\n'
  fi
elif [[ "$kimi_k31_daily" == "true" && "$prepare_only" != "true" ]]; then
  if [[ "$migrate_daily_k3" != "true" && "$workflow_requested" == "true" ]]; then
    python3 -B "$desktop_root/scripts/feat164-daily-deployment.py" ready --stage "$daily_stage" --desktop-root "$desktop_root"
  fi
  printf 'FEAT-164 daily deployment binding verified: %s; stage=%s\n' "$daily_binding_sha" "$daily_stage"
fi

if [[ "$migrate_daily_k3" == "true" ]]; then
  exec env -i PATH="$PATH" HOME="$HOME" \
    YIJIE_ENV=local YIJIE_LOCAL_PROFILE=demo_fast \
    YIJIE_CHAT_MODELS_ENABLED=true YIJIE_KIMI_K31_PRO_CANDIDATE=true \
    YIJIE_FEAT164_DAILY=true YIJIE_FEAT155_SCHEDULED_CANDIDATE=false YIJIE_FEAT155_SCHEDULED_DAILY=true \
    "$bundle_binary" --feat164-migrate-daily-k3
fi
if [[ "$migrate_isolated_k3" == "true" ]]; then
  # Same canonical artifact, but no UI, provider credentials, Host or Runtime.
  exec env -i PATH="$PATH" HOME="$HOME" \
    YIJIE_ENV=local YIJIE_LOCAL_PROFILE=demo_fast \
    YIJIE_CHAT_MODELS_ENABLED=true YIJIE_KIMI_K31_PRO_CANDIDATE=true \
    YIJIE_FEAT155_SCHEDULED_CANDIDATE=true YIJIE_FEAT155_SCHEDULED_DAILY=false \
    "$bundle_binary" --feat164-migrate-isolated-k3
fi

if [[ "$prepare_only" == "true" ]]; then
  printf 'Isolated candidate built; no App launch or model request: %s\n' "$bundle_binary"
  exit 0
fi

exec env \
  -u YIJIE_FEAT164_DAILY_BINDING_FILE \
  -u YIJIE_FEAT164_DAILY_BINDING_SHA256 \
  -u YIJIE_FEAT164_DAILY_STAGE \
  -u YIJIE_WORKFLOW_ENABLED \
  -u YIJIE_WORKFLOW_CREDENTIAL_FILE \
  -u YIJIE_WORKFLOW_COZE_CREDENTIAL_FILE \
  -u VITE_YIJIE_WORKFLOW_CREDENTIAL_FILE \
  -u VITE_YIJIE_WORKFLOW_COZE_CREDENTIAL_FILE \
  -u YIJIE_SCHEDULED_CANDIDATE \
  -u YIJIE_DESKTOP_NATIVE_AUTH_ENABLED \
  -u YIJIE_DESKTOP_AUTH_ENVIRONMENT \
  -u YIJIE_DESKTOP_OIDC_ISSUER \
  -u YIJIE_DESKTOP_OIDC_AUTHORIZATION_ENDPOINT \
  -u YIJIE_DESKTOP_OIDC_TOKEN_ENDPOINT \
  -u YIJIE_DESKTOP_OIDC_JWKS_URI \
  -u YIJIE_DESKTOP_OIDC_REVOCATION_ENDPOINT \
  -u YIJIE_DESKTOP_OIDC_CLIENT_ID \
  -u YIJIE_DESKTOP_API_ORIGIN \
  -u YIJIE_DESKTOP_LOCAL_CA_PEM_PATH \
  -u YIJIE_DESKTOP_LOCAL_CA_SHA256 \
  -u YIJIE_DESKTOP_LOCAL_WHITELIST_LOGIN_ENABLED \
  -u YIJIE_DESKTOP_LOCAL_WHITELIST_IDP_SECRETS_PATH \
  -u YIJIE_FEAT126_S10_TEST_PROFILE_ENABLED \
  -u YIJIE_FEAT126_S10_RUN_ID \
  -u YIJIE_FEAT126_FAKE_RESPONSES_BASE_URL \
  -u YIJIE_FEAT126_S10_RUN_ROOT \
  -u YIJIE_FEAT126_S10_DRIVER_NONCE \
  -u YIJIE_FEAT126_S10_SECURE_STORAGE_ENABLED \
  -u YIJIE_FEAT126_S10_EPHEMERAL_SECRET_BACKEND_ENABLED \
  -u YIJIE_FEAT128_S10_TEST_PROFILE_ENABLED \
  -u YIJIE_FEAT128_SYNTHETIC_ENABLED \
  -u YIJIE_FEAT128_SYNTHETIC_MANIFEST \
  -u YIJIE_MODEL_PROVIDER \
  -u YIJIE_MINIMAX_API_KEY \
  -u YIJIE_KIMI_API_KEY \
  -u KIMI_API_KEY \
  -u MOONSHOT_API_KEY \
  -u YIJIE_MINIMAX_API_KEY_FILE \
  -u YIJIE_FEAT128_IMAGE_GENERATION_ENABLED \
  -u YIJIE_FEAT131_STABLE_ENTRY \
  -u YIJIE_AGENT_HOST_V3_ARTIFACTS_ENABLED \
  -u YIJIE_FEAT134_STREAMING_ENABLED \
  -u VITE_YIJIE_FEAT134_STREAMING_ENABLED \
  -u YIJIE_FEAT136_COMMAND_TOOL_ITEMS_ENABLED \
  -u VITE_YIJIE_FEAT136_EXECUTION_ENABLED \
  -u YIJIE_FEAT137_COMMAND_APPROVAL_ENABLED \
  -u YIJIE_FEAT137_D4_DETERMINISTIC_PRODUCER_ENABLED \
  -u YIJIE_FEAT137_DETERMINISTIC_APPROVAL_PRODUCER \
  -u VITE_YIJIE_FEAT137_APPROVAL_ENABLED \
  "${feat134_environment[@]+"${feat134_environment[@]}"}" \
  "${workflow_environment[@]+"${workflow_environment[@]}"}" \
  VITE_FEAT126_S10_DRIVER=false \
  VITE_FEAT128_S7B_RUNTIME=false \
  VITE_FEAT128_S10D_RUNTIME=false \
  VITE_FEAT128_R8_ENABLED=false \
  VITE_YIJIE_ENV=local \
  VITE_YIJIE_LOCAL_PROFILE=demo_fast \
  VITE_YIJIE_CHAT_LOCAL_UI_ENABLED=true \
  VITE_YIJIE_AUTHORITATIVE_PERMISSION_UI_ENABLED=true \
  VITE_YIJIE_LOCAL_WHITELIST_LOGIN_ENABLED=false \
  YIJIE_ENV=local \
  YIJIE_LOCAL_PROFILE=demo_fast \
  "YIJIE_FEAT155_SCHEDULED_CANDIDATE=$scheduled_candidate" \
  "YIJIE_FEAT155_SCHEDULED_DAILY=$scheduled_daily" \
  YIJIE_CHAT_LOCAL_ENABLED=true \
  YIJIE_CHAT_LOCAL_HOST_ENABLED=true \
  YIJIE_CHAT_LOCAL_OWNER_USER_ID=12500000-0000-4000-8000-000000000001 \
  YIJIE_CHAT_LOCAL_TENANT_ID=12500000-0000-4000-8000-100000000001 \
  YIJIE_CHAT_ARTIFACTS_V3_ENABLED=true \
  "${provider_environment[@]+"${provider_environment[@]}"}" \
  YIJIE_FEAT128_IMAGE_GENERATION_ENABLED="$image_generation_enabled" \
  YIJIE_FEAT131_STABLE_ENTRY="$stable_api_only" \
  YIJIE_AGENT_HOST_BINARY="$host_binary" \
  YIJIE_AGENT_HOST_HOME="$host_home" \
  YIJIE_AGENT_HOST_PORT="$host_port" \
  YIJIE_CODEX_BINARY="$codex_binary" \
  YIJIE_CODEX_MANIFEST="$codex_manifest" \
  YIJIE_CODEX_HOME="$codex_home" \
  "${launch_command[@]}"
