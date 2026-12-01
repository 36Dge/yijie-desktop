import {kimiK31Candidate} from "./chat-model-client";
import { workspaceMemoryScope } from "../authorization/personal-workspace";
import { checkPersonalCreditRefusal } from "./personal-sends";
import { invoke } from "@tauri-apps/api/core";
import * as validatorsLegacy from "./generated/market-host-native-validator.gen";
import * as validatorsCurrent from "./generated/market-host-v2-native-validator.gen";
const validators=kimiK31Candidate ? validatorsCurrent : validatorsLegacy;
import * as selectionValidatorsLegacy from "./generated/market-selection-validator.gen";
import * as selectionValidatorsCurrent from "./generated/market-selection-v2-validator.gen";
const selectionValidators=kimiK31Candidate ? selectionValidatorsCurrent : selectionValidatorsLegacy;
import legacySchema from "../../contracts/market-host-native.schema.json";
import currentSchema from "../../contracts/market-host-v2-native.schema.json";
const schema=kimiK31Candidate ? currentSchema : legacySchema;
import type { Decision, ErrorCode, NativeApprovalDecidePayload, NativeObservation, MarketApproval, RememberedToolRules, ToolsReadMode } from "../domain/market-host-v2-native.generated";
import type { SubmitPayload, SubmissionReceipt } from "../domain/market-selection-v2.generated";

type Transport = (command: string, args: { request: unknown }) => Promise<unknown>;
type Schema = { $ref?: string; type?: string; properties?: Record<string, Schema>; items?: Schema; anyOf?: Schema[] };
const definitions = schema.$defs as unknown as Record<string, Schema>;
// Consume only fields from the generated authority. Future response properties
// are accepted by the wire validator but never spread into renderer state.
function project(definition: Schema, value: unknown): unknown {
  if (value === null) return null;
  if (definition.$ref) return project(definitions[definition.$ref.replace("#/$defs/", "")]!, value);
  if (definition.anyOf?.length === 2 && definition.anyOf[1]?.type === "null") return project(definition.anyOf[0]!, value);
  if (definition.type === "object") {
    const source = value as Record<string, unknown>;
    return Object.fromEntries(Object.entries(definition.properties ?? {}).filter(([key]) => Object.prototype.hasOwnProperty.call(source, key) && source[key] !== undefined).map(([key, child]) => [key, project(child, source[key])]));
  }
  if (definition.type === "array") return (value as unknown[]).map(item => project(definition.items ?? {}, item));
  return value;
}
export class MarketChatError extends Error {
  constructor(readonly code: ErrorCode, readonly outcomeUnknown = false) { super(code); this.name = "MarketChatError"; }
}
export function marketChatErrorMessage(error: unknown): string {
  const code = error instanceof MarketChatError ? error.code : "temporarily_unavailable";
  switch (code) {
    case "permission_mode_unavailable": return "当前连接器执行端尚未接入所选权限模式。请更新客户端，或切换到“请求批准”后发送。";
    case "permission_denied": case "context_invalid": case "authority_mismatch": return "当前授权已变化，请刷新会话授权后重新核对。";
    case "approval_expired": case "approval_stale": case "approval_resolved": return "审批状态已变化，请刷新并查看当前结果。";
    case "selection_stale": return "连接器已变化，请重新选择。";
    case "not_configured": return "连接器所需凭据暂不可用，请检查对应模型或连接器的配置。";
    case "execution_unavailable": case "not_qualified": return "连接器尚未就绪，请前往管理连接器检查授权和连接。";
    case "model_unavailable": return "模型尚未就绪，请检查模型设置。";
    case "operation_uncertain": return "操作结果待确认，请刷新核对原操作；不要重复提交。";
    case "session_not_found": return "当前会话已不可用，请返回会话列表。";
    default: return "暂时无法同步连接器状态，请刷新重试。";
  }
}
export function createMarketHostNativeClient(transport: Transport = invoke) {
  let legacyReadContext: string | null = null;
  async function call(command: string, contextId: string, payload: unknown, mutation: boolean): Promise<unknown> {
    const requestId = crypto.randomUUID(); const request = { schemaVersion: 1, requestId, contextId, payload };
    const isObserve = command === "chat_market_observe_v1";
    const isRules = command === "chat_market_remembered_rules_v1";
    const validateRequest = isRules ? validators.validateNativeRememberedRulesRequest : isObserve ? validators.validateNativeObserveRequest : validators.validateNativeApprovalDecideRequest;
    if (!validateRequest(request)) throw new MarketChatError("invalid_request");
    let response: unknown;
    try { response = await transport(command, { request }); }
    catch (error) {
      if (validators.validateNativeError(error) && error.requestId === requestId) throw new MarketChatError(error.code, error.code === "operation_uncertain");
      throw new MarketChatError(mutation ? "operation_uncertain" : "temporarily_unavailable", mutation);
    }
    const validate = isRules ? validators.validateNativeRememberedRulesResponse : isObserve ? validators.validateNativeObserveResponse : validators.validateNativeApprovalDecideResponse;
    if (!validate(response) || response.requestId !== requestId) throw new MarketChatError(mutation ? "operation_uncertain" : "not_ready", mutation);
    return project(definitions[isRules ? "RememberedToolRules" : isObserve ? "NativeObservation" : "MarketApproval"]!, response.data);
  }
  return {
    async rememberedRules(contextId: string, reference: { installationId: string; revision: number; generation: number }, revoke?: string, after?: string): Promise<RememberedToolRules> {
      return await call("chat_market_remembered_rules_v1", contextId, { reference, ...(revoke ? { revoke } : {}), ...(after ? { after } : {}) }, !!revoke) as RememberedToolRules;
    },
    async observe(contextId: string, sessionId: string, nativeTurnId?: string, toolsRead?: ToolsReadMode): Promise<NativeObservation> {
      const payload = { sessionId, ...(nativeTurnId ? { nativeTurnId } : {}) };
      const mode = legacyReadContext === contextId ? undefined : toolsRead;
      try {
        return await call("chat_market_observe_v1", contextId, { ...payload, ...(mode ? { toolsRead: mode } : {}) }, false) as NativeObservation;
      } catch (error) {
        // An older paired Native reader rejects the additive query field before
        // accessing Host. Retry only this read, never an approval/submission.
        if (!mode || !(error instanceof MarketChatError) || error.code !== "invalid_request") throw error;
        const result = await call("chat_market_observe_v1", contextId, payload, false) as NativeObservation;
        legacyReadContext = contextId;
        return result;
      }
    },
    async decide(contextId: string, payload: NativeApprovalDecidePayload): Promise<MarketApproval> {
      const result = await call("chat_market_approval_decide_v1", contextId, payload, true) as MarketApproval;
      if (result.approvalId !== payload.approvalId || result.decisionId !== payload.decisionId || result.decision !== payload.decision) throw new MarketChatError("operation_uncertain", true);
      return result;
    },
    async submit(contextId: string, payload: SubmitPayload): Promise<SubmissionReceipt> {
      const account = workspaceMemoryScope();
      const requestId = crypto.randomUUID(); const request = { schemaVersion: 1, requestId, contextId, payload };
      if (!selectionValidators.validateSubmitRequest(request)) throw new MarketChatError("invalid_request");
      let response: unknown;
      try { response = await transport("chat_market_submit_v1", { request }); }
      catch (error) {
        if (selectionValidators.validateError(error) && error.requestId === requestId) {
          if (error.code === "permission_denied") await checkPersonalCreditRefusal(account, contextId, requestId);
          throw new MarketChatError(error.code);
        }
        throw new MarketChatError("operation_uncertain", true);
      }
      if (!selectionValidators.validateSubmitResponse(response) || response.requestId !== requestId || response.data.submissionOperationId !== payload.operationId || (payload.sessionId && response.data.sessionId !== payload.sessionId)) throw new MarketChatError("operation_uncertain", true);
      const r = response.data;
      return { outcome: r.outcome, sessionId: r.sessionId, localTurnId: r.localTurnId, submissionOperationId: r.submissionOperationId, turnOperationId: r.turnOperationId, selectionDigest: r.selectionDigest };
    },
  };
}
export const marketHostNativeClient = createMarketHostNativeClient();
export type MarketHostNativeClient = ReturnType<typeof createMarketHostNativeClient>;
export type { Decision };
